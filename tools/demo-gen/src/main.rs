//! demo-gen: deterministic Austin demo dataset for Aperture.
//!
//!   demo-gen [generate] [--format web|sql|summary] [--sources DIR] [--out DIR] [--seed N] [--start YYYY-MM-DD] [--months N]
//!   demo-gen plan       (prints the planned visits)
//!   demo-gen check      [--sources DIR] [--seed N] [--start YYYY-MM-DD] [--months N]
//!
//! `--format web` (default) writes web/src/mocks/datasets/austin/; `--format sql` prints a
//! TeslaMate-compatible SQL seed to stdout (`demo-gen --format sql > austin.sql`).

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use chrono::{Datelike, NaiveDate, TimeZone};

use demo_gen::{check, schedule::TZ, sim, sources, sql, summary, web};

pub const DEFAULT_SEED: u64 = 20_221_014;

struct Args {
    cmd: String,
    format: String,
    sources: PathBuf,
    out: PathBuf,
    seed: u64,
    start: Option<NaiveDate>,
    months: u32,
}

fn parse() -> Result<Args> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut a = Args {
        cmd: "generate".into(),
        format: "web".into(),
        sources: root.join("sources/austin"),
        out: root.join("../../web/src/mocks/datasets/austin"),
        seed: DEFAULT_SEED,
        start: None,
        months: 12,
    };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        let mut val = || it.next().context(format!("{x} needs a value"));
        match x.as_str() {
            "generate" | "check" | "plan" => a.cmd = x.clone(),
            "--format" => a.format = val()?,
            "--sources" => a.sources = val()?.into(),
            "--out" => a.out = val()?.into(),
            "--seed" => a.seed = val()?.parse()?,
            "--start" => a.start = Some(NaiveDate::parse_from_str(&val()?, "%Y-%m-%d")?),
            "--months" => a.months = val()?.parse()?,
            "-h" | "--help" => {
                println!("{}", include_str!("main.rs").lines().take(8).map(|l| l.trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
                std::process::exit(0);
            }
            other => bail!("unknown argument {other}"),
        }
    }
    Ok(a)
}

fn add_months(d: NaiveDate, m: u32) -> NaiveDate {
    let total = d.year() * 12 + d.month0() as i32 + m as i32;
    NaiveDate::from_ymd_opt(total.div_euclid(12), total.rem_euclid(12) as u32 + 1, 1).unwrap()
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<bool> {
    let a = parse()?;
    let src = sources::load(&a.sources)?;
    // default span: the first full month covered by the weather data, 12 months
    let start = a.start.unwrap_or_else(|| {
        src.weather
            .coverage()
            .map(|(t, _)| {
                let d = TZ.timestamp_opt(t + 86_399, 0).unwrap().date_naive();
                if d.day() == 1 { d } else { add_months(d.with_day(1).unwrap(), 1) }
            })
            .unwrap_or(NaiveDate::from_ymd_opt(2025, 12, 1).unwrap())
    });
    let end = add_months(start, a.months);
    let s = sim::run(&src, &sim::Config { seed: a.seed, start, end })?;
    let sum = summary::summarize(&s);
    let log = |m: String| eprintln!("{m}");
    log(format!(
        "simulated {start} → {end} (seed {}): {} drives, {} positions, {} charges, {} charge samples",
        a.seed,
        s.drives.len(),
        s.positions.len(),
        s.charges.len(),
        s.csamples.len()
    ));
    match (a.cmd.as_str(), a.format.as_str()) {
        ("plan", _) => {
            for v in &s.plan.visits {
                let f = |t: i64| TZ.timestamp_opt(t, 0).unwrap().format("%a %Y-%m-%d %H:%M").to_string();
                println!("{}  →  {}  {:<18} {:?} {}", f(v.start), v.end.map(f).unwrap_or_else(|| match v.stay { Some(x) => format!("(+{} min)", x / 60), None => "(after charge)".into() }), v.place, v.purpose, v.label);
            }
            Ok(true)
        }
        ("check", _) => {
            sum.print();
            let r = check::run(&s, &src, &sum);
            println!("Checks");
            r.print();
            println!("{}", if r.ok() { "all checks passed" } else { "CHECKS FAILED" });
            Ok(r.ok())
        }
        (_, "sql") => {
            let stdout = std::io::stdout();
            let mut lock = std::io::BufWriter::new(stdout.lock());
            sql::write(&s, &src, &mut lock)?;
            Ok(true)
        }
        (_, "summary") => {
            sum.print();
            Ok(true)
        }
        (_, "web") => {
            let r = check::run(&s, &src, &sum);
            if !r.ok() {
                r.print();
                bail!("checks failed; not writing the dataset");
            }
            let files = web::write(&s, &src, &sum, &a.out)?;
            let total: u64 = files.iter().map(|f| f.1).sum();
            sum.print();
            println!("wrote {} files, {:.1} MB to {}", files.len(), total as f64 / 1e6, a.out.display());
            Ok(true)
        }
        (_, f) => bail!("unknown format {f}"),
    }
}
