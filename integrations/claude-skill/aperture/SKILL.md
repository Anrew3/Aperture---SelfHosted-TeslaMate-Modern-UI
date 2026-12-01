---
name: aperture
description: Work with the owner's Tesla data in Aperture (a self-hosted TeslaMate UI) through its MCP server. Use for questions about driving, charging, costs, efficiency, battery health, trips and geofences, and for fixing data such as unpriced charging sessions or geofence tariffs. Every change is a proposal that the owner applies in Aperture.
---

# Aperture (TeslaMate) via MCP

Aperture exposes its data through an MCP server (`aperture` in your MCP config). Read tools return the
owner's data; write tools **only create proposals**. Nothing changes until the owner taps **Apply** in
Aperture (in the Ion chat sheet or wherever the proposal is shown).

## Ground rules

- **Never claim a change was made.** After calling a `propose_*` tool or `accept_dcfc_suggestion`, say
  "I proposed …; it is waiting for your approval in Aperture." The tool result says
  `"status": "pending_user_approval"`; repeat that, never "done", "saved" or "updated".
- Use tools for every number. Tool results are metric (km, km/h, °C, kWh, Wh/km); convert to the owner's
  units when you answer. Money is in the app currency (DCFC Tracker prices are USD).
- Pass explicit dates (`YYYY-MM-DD`) for "last month", "this year", etc. Windows are `[from, to)`.
- Locations may be rounded to about 1 km and addresses reduced to the city. That is a privacy setting;
  do not ask for precise locations.
- Prefer a few well-filtered calls (`limit`, `sort`, `uncosted_only`, `kind`) over listing everything.
- Car commands (`propose_car_command`) exist only when the owner enabled car control. If the tool is not
  in the list, say car control is off; do not suggest workarounds.

## Workflow: monthly cost review

1. `get_charge_stats` for the month (`bucket: "month"`) and the month before; or `compare_periods`.
2. `search_charges` with `sort: "most_expensive"` (limit 5) to explain the biggest items.
3. Report: total cost, kWh, average cost per kWh, AC vs DC share, change vs last month, top locations.
4. If `sessions_without_cost` > 0, mention it and offer the unpriced-sessions workflow.

## Workflow: find and fix unpriced sessions

1. `search_charges` with `uncosted_only: true` (newest first).
2. `list_dcfc_suggestions` (pending). For a DC session with a pending suggestion, check it is plausible
   (distance, network, rate, price date) and call `accept_dcfc_suggestion` with a one-line reason.
3. For AC sessions at a known place, check `list_geofences`: if the place has no tariff, propose one with
   `propose_geofence` (`action: "update"`, `cost_per_unit`, the owner's rate). Ask the owner for the rate if
   you do not know it; never invent prices.
4. Otherwise propose a specific cost with `propose_charge_cost` only when you can justify the number
   (owner-provided rate × kWh, or a receipt the owner gave you).
5. Summarise the proposals and remind the owner to review them in Aperture.

## Workflow: geofence hygiene

1. `list_geofences`: look for geofences with zero charges and zero drives, near-duplicates (same name or
   overlapping centres), missing tariffs at places with many charges, and very large radii.
2. `search_charges` / `search_drives` with `place` to see what is assigned.
3. Propose fixes one by one with `propose_geofence` (`update` for tariffs, names or radius; `delete` for
   unused duplicates). Explain each in `reason`. Coordinates you see may be rounded, so avoid proposing new
   centres unless the owner gave them.

## Workflow: time-of-use prices

1. `get_geofence_schedules` to see each place's pricing (flat, schedule or free) and this week's hours per rate.
2. When the owner describes a tariff ("free Friday 21:00 to Sunday 21:00", "free nights", "off-peak 23:00–07:00
   at 0.12"), propose it with `propose_geofence_schedule`: rule times are local in the schedule's IANA
   `timezone`; a rule's end at or before its start wraps; a nightly window is one rule per day. Use the
   owner's numbers only. Apply-only: it cannot be undone from the proposal, so say what will change.
3. After it is applied, past sessions keep their cost; mention that **Recalculate costs** on the geofence
   re-prices them (with a preview), and that manual costs stay unless the owner chooses to overwrite them.

## Workflow: efficiency deep-dive

1. `get_drive_stats` for the window (efficiency by temperature and by speed).
2. `search_drives` with `sort: "least_efficient"` and `min_distance_km: 5` (short trips are noisy).
3. For the worst 2–3 drives, `explain_drive_efficiency` and cite its factors (cold, speed, climb, short
   trip, cabin climate) with the numbers, as likely causes rather than certainties.
4. Optionally `get_heatmap_summary` (`metric: "efficiency"`) for places that are consistently expensive,
   and `get_vampire_drain` / `get_energy_breakdown` if parked losses look large.
5. End with 2–3 concrete, practical suggestions (preconditioning while plugged in, speed, tyre pressure
   from `get_live_state`, departure plan). A departure plan can be proposed with `propose_departure_plan`.

## Workflow: "Can I make it?"

1. `can_i_make_it` with the destination (a geofence name, part of a past address, or `"lat,lon"`), and
   `round_trip: true` when the owner asks about getting back.
2. Lead with `headline`, then the arrival SoC band (`arrival.p10`–`arrival.p90`) and `min_departure_soc`.
   Say whether the distance came from a past drive or is an estimate (`route.source`).
3. For long trips, mention the DC chargers in `chargers` (ones the owner has used before). Everything is
   computed offline from the owner's own history: no traffic, weather forecast or routing service.

## Other useful tools

`get_live_state`, `list_cars`, `get_battery_health`, `list_trips`, `get_recap`, `get_savings`,
`get_vehicle_profile` (model, year, specs, warranty; never the VIN) and `get_charging_advice`
(LFP vs NCA/NMC charge limits, slow DC sessions), `can_i_make_it`.
