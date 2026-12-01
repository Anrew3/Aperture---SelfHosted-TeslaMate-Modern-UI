//! Offline Tesla VIN decoder (no network).
//!
//! Code tables come from Tesla's own 49 CFR Part 565 VIN-deciphering submissions to NHTSA
//! ("Manufacturer Information" documents on vpic.nhtsa.dot.gov/mid, model years 2016 and
//! 2020–2026) and Tesla's service manuals ("Vehicle Identification Number" pages). Codes that
//! appear only in a service manual say so in their label. Anything not in these tables is
//! reported as `"unknown"`, never guessed.
//!
//! Sources:
//! - check digit: 49 CFR 565.15 <https://www.ecfr.gov/current/title-49/part-565/section-565.15>
//! - NHTSA MID filings: <https://vpic.nhtsa.dot.gov/mid/home/displayfile/{id}> for ids
//!   c881c80a-6760-4533-acc6-5ef78e96f316 (2016), 54414e8c-d20d-4011-8158-48838c122a87 (2020),
//!   6d69b71a-c68b-4902-9ee6-99132b1a1f7c and b523d13b-86a0-41d0-b24e-afbf5aa0c301 (2021),
//!   c11fdc1d-eee9-482d-a39b-13e238d92986 (2022), 7404ccb6-76c0-4d3f-a0b3-59f7db3aa617 and
//!   caf05bbc-32a2-41ca-b55a-0fffc2ddc26d (2023), fbec7f77-5e2b-4d06-b46c-267e7327c2ff and
//!   9e960dca-5b88-4e55-9c9e-4609dd2ae93a (2024), 6ce6db08-3e3b-432e-8c4b-8cd7b6bd49f9 (2025),
//!   99dd379c-c019-4015-9104-7444e78d3b10 (2026)
//! - Tesla service manuals (VIN pages) for Model S, 3 (incl. 2024), X, Y (incl. 2025) and Cybertruck
//!   on service.tesla.com.
//!
//! Position 7 ("fuel type"): Tesla's filings say `E` = "Electric" and one 2024 filing adds
//! `F` = "Electric – Lithium Iron Phosphate Battery". `E` does **not** say NCA vs NMC (and later
//! filings drop `F` while LFP cars are still built), so only `F` yields a chemistry hint; the
//! chemistry otherwise comes from the spec table.
//!
//! For cars built in Shanghai and Berlin the service manuals note that position 10 is the
//! build year rather than the model year.

use serde::Serialize;

use super::Chemistry;

/// One decoded VIN position (or group of positions).
#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct VinCode {
    pub code: String,
    /// `"unknown"` when the code is not in the reviewed tables.
    pub label: String,
    pub known: bool,
}

impl VinCode {
    fn new(code: &str, label: Option<&str>) -> Self {
        Self { code: code.to_string(), label: label.unwrap_or(UNKNOWN).to_string(), known: label.is_some() }
    }
}

pub const UNKNOWN: &str = "unknown";

/// The decode of one VIN. It never contains the VIN itself.
#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct VinDecode {
    pub valid_format: bool,
    pub check_digit_ok: bool,
    pub manufacturer: VinCode,
    pub region: Option<String>,
    pub model: VinCode,
    pub body: VinCode,
    pub restraints: VinCode,
    pub battery: VinCode,
    pub chemistry_hint: Chemistry,
    pub drive_unit: VinCode,
    pub motors: Option<u8>,
    pub model_year: Option<i32>,
    pub plant: VinCode,
}

/// 17 characters, `A–Z`/`0–9` without `I`, `O`, `Q`.
pub fn valid_format(vin: &str) -> bool {
    vin.len() == 17 && vin.bytes().all(|b| b.is_ascii_digit() || (b.is_ascii_uppercase() && !matches!(b, b'I' | b'O' | b'Q')))
}

/// 49 CFR 565.15(c) transliteration.
fn translit(c: u8) -> Option<u32> {
    Some(match c {
        b'0'..=b'9' => (c - b'0') as u32,
        b'A' | b'J' => 1,
        b'B' | b'K' | b'S' => 2,
        b'C' | b'L' | b'T' => 3,
        b'D' | b'M' | b'U' => 4,
        b'E' | b'N' | b'V' => 5,
        b'F' | b'W' => 6,
        b'G' | b'P' | b'X' => 7,
        b'H' | b'Y' => 8,
        b'R' | b'Z' => 9,
        _ => return None,
    })
}

const WEIGHTS: [u32; 17] = [8, 7, 6, 5, 4, 3, 2, 10, 0, 9, 8, 7, 6, 5, 4, 3, 2];

/// The check digit (position 9) a VIN should carry: `'0'..='9'` or `'X'`.
pub fn compute_check_digit(vin: &str) -> Option<char> {
    if vin.len() != 17 {
        return None;
    }
    let mut sum = 0;
    for (i, b) in vin.bytes().enumerate() {
        sum += translit(b)? * WEIGHTS[i];
    }
    Some(match sum % 11 {
        10 => 'X',
        r => char::from(b'0' + r as u8),
    })
}

pub fn check_digit_ok(vin: &str) -> bool {
    valid_format(vin) && compute_check_digit(vin) == vin.chars().nth(8)
}

/// `"***********"` + the last 6 characters (the only form a VIN leaves the backend in).
pub fn mask(vin: &str) -> String {
    let v = vin.trim();
    let n = v.chars().count();
    let tail: String = v.chars().skip(n.saturating_sub(6)).collect();
    format!("{}{tail}", "*".repeat(n.saturating_sub(6).max(11)))
}

/// Normalises TeslaMate's `cars.vin` (trim, upper-case).
pub fn normalize(vin: &str) -> String {
    vin.trim().to_ascii_uppercase()
}

/// Position 10 → year, restricted to Tesla's production years (2008 ..= `max_year`).
pub fn model_year(code: char, max_year: i32) -> Option<i32> {
    const CYCLE: &str = "ABCDEFGHJKLMNPRSTVWXY123456789";
    let i = CYCLE.find(code)? as i32;
    [2010 + i, 1980 + i].into_iter().find(|y| (2008..=max_year).contains(y))
}

/// Model line names (position 4).
pub fn model_name(code: &str) -> Option<&'static str> {
    Some(match code {
        "S" => "Model S",
        "3" => "Model 3",
        "X" => "Model X",
        "Y" => "Model Y",
        "C" => "Cybertruck",
        "T" => "Semi",
        "R" => "Roadster",
        _ => return None,
    })
}

fn wmi(code: &str) -> (Option<&'static str>, Option<&'static str>) {
    match code {
        "5YJ" => (Some("Tesla, Inc. (USA)"), Some("North America")),
        "7SA" => (Some("Tesla, Inc. (USA), multipurpose vehicle"), Some("North America")),
        "7G2" => (Some("Tesla, Inc. (USA), truck"), Some("North America")),
        "LRW" => (Some("Tesla (Giga Shanghai, China)"), Some("Asia")),
        "XP7" => (Some("Tesla (Giga Berlin, Germany)"), Some("Europe")),
        // Secondary source only (Roadster, Lotus-registered WMI).
        "SFZ" => (Some("Tesla Roadster (UK-registered WMI)"), Some("Europe")),
        _ => (None, None),
    }
}

fn body(model: &str, c: char, year: Option<i32>) -> Option<&'static str> {
    Some(match (model, c) {
        // Service manual: 2012–2013 Model S used position 5 for drive side + drive.
        ("S", 'A') if year.is_some_and(|y| y <= 2013) => "LHD, rear-wheel drive (2012–2013)",
        ("S", 'B') if year.is_some_and(|y| y <= 2013) => "LHD, all-wheel drive (2012–2013)",
        ("S", 'C') if year.is_some_and(|y| y <= 2013) => "RHD, rear-wheel drive (2012–2013)",
        ("S", 'D') if year.is_some_and(|y| y <= 2013) => "RHD, all-wheel drive (2012–2013)",
        ("S", 'A') => "5-door hatchback, left-hand drive",
        ("S", 'B') => "5-door hatchback, right-hand drive",
        ("X", 'C') => "Multipurpose vehicle (Class E), left-hand drive",
        ("X", 'D') => "Multipurpose vehicle (Class E), right-hand drive",
        ("3", 'E') => "4-door sedan, left-hand drive",
        ("3", 'F') => "4-door sedan, right-hand drive",
        ("Y", 'G') => "Multipurpose vehicle (Class D), left-hand drive",
        ("Y", 'H') => "Multipurpose vehicle (Class D), right-hand drive",
        ("C", 'E') => "Pickup truck",
        ("T", 'A') => "Day cab (short)",
        ("T", 'B') => "Day cab",
        _ => return None,
    })
}

fn restraints(model: &str, c: char) -> Option<&'static str> {
    Some(match (model, c) {
        ("S" | "3", '1') => "Seat belts (front row + 3 second row); front, side and knee airbags, passenger occupant detection",
        ("3", '7') => "Seat belts; front and side airbags, no knee airbags (service manual)",
        ("X" | "Y", 'A') => "Seat belts (front row + 3 second row + 2 third row); front, side and knee airbags, passenger occupant detection",
        ("X" | "Y", 'B') => "Seat belts (front row + 2 second row + 2 third row); front, side and knee airbags, passenger occupant detection",
        ("X" | "Y", 'D') => "Seat belts (front row + 3 second row); front, side and knee airbags, passenger occupant detection",
        ("X" | "Y", 'C') => "Seat belts; front and side airbags, no knee airbags (service manual)",
        // Tesla's Cybertruck filings use position 6 for the GVWR class.
        ("C", 'G') => "GVWR class 2G",
        ("C", 'H') => "GVWR class 2H",
        _ => return None,
    })
}

fn battery(model: &str, c: char) -> (Option<&'static str>, Chemistry) {
    match (model, c) {
        (_, 'E') => (Some("Electric"), Chemistry::Unknown),
        (_, 'F') => (Some("Electric – lithium iron phosphate (LFP)"), Chemistry::Lfp),
        // Model S 2012–2013 (service manual): on-board charger / DC fast charge.
        ("S", 'A') => (Some("Electric, 10 kW on-board charger (2012–2013)"), Chemistry::Unknown),
        ("S", 'B') => (Some("Electric, 20 kW on-board charger (2012–2013)"), Chemistry::Unknown),
        ("S", 'C') => (Some("Electric, 10 kW charger + DC fast charge (2012–2013)"), Chemistry::Unknown),
        ("S", 'D') => (Some("Electric, 20 kW charger + DC fast charge (2012–2013)"), Chemistry::Unknown),
        // Model S 2014–2015 (service manual).
        ("S", 'S') => (Some("Standard-capacity lithium-ion (2014–2015)"), Chemistry::Unknown),
        ("S", 'H') => (Some("High-capacity lithium-ion (2014–2015)"), Chemistry::Unknown),
        ("S", 'V') => (Some("Ultra-high-capacity lithium-ion (2015)"), Chemistry::Unknown),
        _ => (None, Chemistry::Unknown),
    }
}

fn drive(model: &str, c: char) -> (Option<&'static str>, Option<u8>) {
    let (label, motors) = match (model, c) {
        ("S" | "X", '1') => ("Single motor – standard", 1),
        ("S" | "X", '2') => ("Dual motor – standard", 2),
        ("S" | "X", '3') => ("Single motor – performance", 1),
        ("S" | "X", '4') => ("Dual motor – performance", 2),
        ("S" | "X", '5') => ("Dual motor (2021+)", 2),
        ("S" | "X", '6') => ("Tri motor (Plaid)", 3),
        // Model S 2012–2013 (service manual): motor + battery tier.
        ("S", 'C') => ("Base motor, 31–40 kWh battery tier (2012–2013)", 1),
        ("S", 'G') => ("Base motor, 51–60 kWh battery tier (2012–2013)", 1),
        ("S", 'N') => ("Base motor, 81–90 kWh battery tier (2012–2013)", 1),
        ("S", 'P') => ("Performance motor, 81–90 kWh battery tier (2012–2013)", 1),
        ("3", 'A') => ("Single motor", 1),
        ("3", 'B') => ("Dual motor – standard", 2),
        ("3", 'C') => ("Dual motor – performance", 2),
        ("3", 'T') => ("Dual motor – performance", 2),
        ("3" | "Y", 'J') => ("Single motor (service manual)", 1),
        ("3" | "Y", 'K') => ("Dual motor (service manual)", 2),
        ("3" | "Y", 'R') => ("Single motor, 3DU 600 A (service manual)", 1),
        ("3" | "Y", 'S') => ("Single motor, DUB 600 A (service manual)", 1),
        ("Y", 'D') => ("Single motor", 1),
        ("Y", 'E') => ("Dual motor – standard", 2),
        ("Y", 'F') => ("Dual motor – performance", 2),
        ("Y", 'L') => ("Dual motor – performance (service manual)", 2),
        ("C", 'C') => ("Single motor – standard", 1),
        ("C", 'D') => ("Dual motor – standard", 2),
        ("C", 'E') => ("Tri motor – performance", 3),
        ("T", 'B') => return (Some("Dual drive rear axle, air brakes"), None),
        _ => return (None, None),
    };
    (Some(label), Some(motors))
}

fn plant(c: char) -> Option<&'static str> {
    Some(match c {
        'F' => "Fremont, California, USA",
        'A' => "Austin, Texas, USA",
        'N' => "Reno, Nevada, USA",
        'C' => "Shanghai, China",
        'B' => "Grünheide (Berlin), Germany",
        _ => return None,
    })
}

/// Decodes a VIN. `max_year` bounds the model year (pass next year).
/// A VIN with a bad format still gets a result: every position is then "unknown".
pub fn decode(raw: &str, max_year: i32) -> VinDecode {
    let vin = normalize(raw);
    let ok = valid_format(&vin);
    let ch = |i: usize| if ok { vin.as_bytes()[i] as char } else { '?' };
    let s = |c: char| c.to_string();
    let w = if ok { &vin[0..3] } else { "?" };
    let (manufacturer, region) = wmi(w);
    let tesla = manufacturer.is_some();
    let model_code = s(ch(3));
    let model = if tesla { model_name(&model_code) } else { None };
    let m = if model.is_some() { model_code.as_str() } else { "" };
    let year = if ok { model_year(ch(9), max_year) } else { None };
    let (bat, chem) = battery(m, ch(6));
    let (du, motors) = drive(m, ch(7));
    VinDecode {
        valid_format: ok,
        check_digit_ok: ok && check_digit_ok(&vin),
        manufacturer: VinCode::new(w, manufacturer),
        region: region.map(String::from),
        model: VinCode::new(&model_code, model),
        body: VinCode::new(&s(ch(4)), body(m, ch(4), year)),
        restraints: VinCode::new(&s(ch(5)), restraints(m, ch(5))),
        battery: VinCode::new(&s(ch(6)), bat),
        chemistry_hint: chem,
        drive_unit: VinCode::new(&s(ch(7)), du),
        motors,
        model_year: year,
        plant: VinCode::new(&s(ch(10)), if tesla { plant(ch(10)) } else { None }),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Builds a FAKE VIN with a valid check digit: `prefix8` + check digit + year + plant + "000000".
    /// Serial 000000 is never assigned to a real car.
    pub fn fake_vin(prefix8: &str, year: char, plant: char) -> String {
        let draft = format!("{prefix8}0{year}{plant}000000");
        let cd = compute_check_digit(&draft).unwrap();
        format!("{prefix8}{cd}{year}{plant}000000")
    }

    #[test]
    fn check_digit_algorithm() {
        // Values computed by hand (weights × transliteration, mod 11) for FAKE VINs (serial 000000).
        assert_eq!(compute_check_digit("5YJ3E1EA0XF000000"), Some('7'));
        assert_eq!(compute_check_digit("5YJ3E4EB0MF000000"), Some('X'));
        assert!(check_digit_ok("5YJ3E4EBXMF000000"));
        let v = fake_vin("5YJ3E1EB", 'M', 'F');
        assert!(check_digit_ok(&v), "{v}");
        let mut bad = v.clone().into_bytes();
        bad[8] = if bad[8] == b'0' { b'1' } else { b'0' };
        assert!(!check_digit_ok(std::str::from_utf8(&bad).unwrap()));
        // I/O/Q are not allowed anywhere.
        assert!(!valid_format("5YJ3E1EB0MF00000O"));
        assert!(!valid_format("5YJ3E1EB0MF0000"));
        assert_eq!(compute_check_digit("short"), None);
    }

    #[test]
    fn masking() {
        assert_eq!(mask("5YJ3E1EA0XF000000"), "***********000000");
        assert_eq!(mask(" abc "), "***********abc");
        assert!(!mask("5YJ3E1EA0XF123456").contains("5YJ"));
    }

    #[test]
    fn model_years() {
        assert_eq!(model_year('C', 2027), Some(2012));
        assert_eq!(model_year('M', 2027), Some(2021));
        assert_eq!(model_year('V', 2027), Some(2027));
        assert_eq!(model_year('8', 2027), Some(2008));
        assert_eq!(model_year('X', 2027), None, "1999/2029 are outside Tesla's years");
        assert_eq!(model_year('I', 2027), None);
    }

    #[test]
    fn decodes_model_3() {
        let d = decode(&fake_vin("5YJ3E1EB", 'M', 'F'), 2027);
        assert!(d.valid_format && d.check_digit_ok);
        assert_eq!(d.manufacturer.label, "Tesla, Inc. (USA)");
        assert_eq!(d.region.as_deref(), Some("North America"));
        assert_eq!(d.model.label, "Model 3");
        assert_eq!(d.body.label, "4-door sedan, left-hand drive");
        assert!(d.restraints.known);
        assert_eq!(d.battery.label, "Electric");
        assert_eq!(d.chemistry_hint, Chemistry::Unknown, "E does not name a chemistry");
        assert_eq!(d.drive_unit.label, "Dual motor – standard");
        assert_eq!(d.motors, Some(2));
        assert_eq!(d.model_year, Some(2021));
        assert_eq!(d.plant.label, "Fremont, California, USA");
    }

    #[test]
    fn decodes_lfp_and_other_plants() {
        let d = decode(&fake_vin("LRW3E7FA", 'N', 'C'), 2027);
        assert_eq!(d.manufacturer.code, "LRW");
        assert_eq!(d.region.as_deref(), Some("Asia"));
        assert_eq!(d.battery.code, "F");
        assert_eq!(d.chemistry_hint, Chemistry::Lfp);
        assert_eq!(d.restraints.label, "Seat belts; front and side airbags, no knee airbags (service manual)");
        assert_eq!(d.plant.label, "Shanghai, China");
        let y = decode(&fake_vin("XP7YGCEF", 'R', 'B'), 2027);
        assert_eq!(y.model.label, "Model Y");
        assert_eq!(y.drive_unit.label, "Dual motor – performance");
        assert_eq!(y.plant.label, "Grünheide (Berlin), Germany");
        let ct = decode(&fake_vin("7G2CEHED", 'R', 'A'), 2027);
        assert_eq!(ct.model.label, "Cybertruck");
        assert_eq!(ct.body.label, "Pickup truck");
        assert_eq!(ct.restraints.label, "GVWR class 2H");
        assert_eq!(ct.drive_unit.label, "Dual motor – standard");
        assert_eq!(ct.plant.label, "Austin, Texas, USA");
        let plaid = decode(&fake_vin("5YJSA1E6", 'M', 'F'), 2027);
        assert_eq!(plaid.drive_unit.label, "Tri motor (Plaid)");
        assert_eq!(plaid.motors, Some(3));
        let old = decode(&fake_vin("5YJSA1H2", 'E', 'F'), 2027);
        assert_eq!(old.battery.label, "High-capacity lithium-ion (2014–2015)");
    }

    #[test]
    fn unknown_codes_are_not_guessed() {
        // Z at 7 and 8, Q-free unknown plant 'Z', unknown WMI for the second.
        let d = decode(&fake_vin("5YJ3E1ZZ", 'M', 'Z'), 2027);
        assert_eq!(d.battery.label, UNKNOWN);
        assert!(!d.battery.known);
        assert_eq!(d.drive_unit.label, UNKNOWN);
        assert_eq!(d.motors, None);
        assert_eq!(d.plant.label, UNKNOWN);
        let other = decode(&fake_vin("1ABCDEFG", 'K', 'P'), 2027);
        assert!(!other.manufacturer.known);
        assert_eq!(other.model.label, UNKNOWN);
        assert_eq!(other.plant.label, UNKNOWN, "plant codes are Tesla-specific");
        let junk = decode("not a vin", 2027);
        assert!(!junk.valid_format && !junk.check_digit_ok);
        assert_eq!(junk.model_year, None);
        // The repo's demo VIN: valid format, year X is outside Tesla's range.
        let demo = decode("5YJ3E1EA0XF000000", 2027);
        assert!(demo.valid_format);
        assert!(!demo.check_digit_ok);
        assert_eq!(demo.model_year, None);
    }
}
