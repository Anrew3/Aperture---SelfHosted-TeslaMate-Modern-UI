#!/usr/bin/env bash
# Extracts the demo's Austin + central Texas basemap from a dated Protomaps planet build into one
# .pmtiles file. Used by the Pages deploy (.github/workflows/demo.yml) and by CI, which caches the
# result (keyed on this file) so the smoke test checks the real basemap flow on every change.
#   scripts/fetch-basemap.sh <out.pmtiles>          (Linux x86_64; needs curl, sha256sum, tar)
set -euo pipefail

out="${1:?usage: fetch-basemap.sh <out.pmtiles>}"

# go-pmtiles CLI, pinned and checksum-verified (sha256 of the release asset).
PMTILES_VERSION='1.31.2'
PMTILES_SHA256='3ed7dbf4ec2e6dfe5e25b6f70d1ffc932729f93c86db353bf514dd71010a312f'
# A dated Protomaps planet build that is kept in the archive (see build-metadata.protomaps.dev/builds.json).
PROTOMAPS_BUILD='20260811'
# The demo dataset is in Austin, TX: the metro area in street detail (z11-14), plus central Texas
# (San Antonio, Houston, Dallas-Fort Worth corridors and their Superchargers) as an overview (z0-10).
# The two zoom ranges are disjoint, so `pmtiles merge` joins them into one ~31 MB basemap.
BASEMAP_METRO_BBOX='-98.05,30.05,-97.40,30.65'
BASEMAP_REGION_BBOX='-99.2,29.0,-94.9,33.1'

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

f="go-pmtiles_${PMTILES_VERSION}_Linux_x86_64.tar.gz"
curl -fsSLo "$work/$f" "https://github.com/protomaps/go-pmtiles/releases/download/v${PMTILES_VERSION}/$f"
echo "${PMTILES_SHA256}  $work/$f" | sha256sum -c -
tar -xzf "$work/$f" -C "$work" pmtiles
pm="$work/pmtiles"
"$pm" version

src="https://build.protomaps.com/${PROTOMAPS_BUILD}.pmtiles"
"$pm" extract "$src" "$work/region.pmtiles" --bbox="${BASEMAP_REGION_BBOX}" --maxzoom=10
"$pm" extract "$src" "$work/metro.pmtiles" --bbox="${BASEMAP_METRO_BBOX}" --minzoom=11 --maxzoom=14
mkdir -p "$(dirname "$out")"
"$pm" merge "$work/region.pmtiles" "$work/metro.pmtiles" "$out"
ls -lh "$out"
size=$(stat -c %s "$out")
test "$size" -lt 62914560 || { echo "basemap is over 60 MB"; exit 1; }
