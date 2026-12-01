#!/usr/bin/env bash
# Apply the branch protection Scorecard's Branch-Protection and Code-Review checks look for.
# Needs `gh` authenticated as a repo admin. Idempotent: re-run to change settings.
#
#   scripts/apply-branch-protection.sh            # no approvals required yet (solo maintainer)
#   APPROVALS=1 scripts/apply-branch-protection.sh # once a second reviewer account exists
#
# With APPROVALS>=1 and admins enforced, nobody can merge their own PR; a second account
# with write access must approve. Do not enable it before that account exists.
set -euo pipefail

REPO="${REPO:-ApertureEV/aperture}"
BRANCH="${BRANCH:-main}"
APPROVALS="${APPROVALS:-0}"
# Code Owner review cannot be met on your own PRs (authors cannot approve themselves), so it is
# opt-in: only set CODE_OWNERS=true once a different account is listed in CODEOWNERS.
CODE_OWNERS="${CODE_OWNERS:-false}"

# Check-run names (path-filtered workflows such as egress-proxy are left out on purpose:
# a required check that never runs would block every PR that doesn't touch its paths).
# `image-build` is the always-reporting gate over the path-filtered image builds.
CHECKS='["web","backend (default)","backend (car-control)","gitleaks","egress-integrity",
"cargo-deny (backend)","cargo-deny (egress-proxy)","cargo-deny (tools/demo-gen-fetch)",
"codeql (rust)","codeql (javascript-typescript)","codeql (python)","codeql (actions)",
"image-build"]'

if [ "$APPROVALS" -ge 1 ]; then
  REVIEWS='{"required_approving_review_count":'"$APPROVALS"',"dismiss_stale_reviews":true,"require_code_owner_reviews":'"$CODE_OWNERS"',"require_last_push_approval":true}'
else
  REVIEWS='null'
fi

gh api -X PUT "repos/$REPO/branches/$BRANCH/protection" --input - <<JSON
{
  "required_status_checks": {"strict": true, "contexts": $(echo "$CHECKS" | tr -d '\n')},
  "enforce_admins": true,
  "required_pull_request_reviews": $REVIEWS,
  "restrictions": null,
  "required_linear_history": true,
  "allow_force_pushes": false,
  "allow_deletions": false,
  "required_conversation_resolution": true
}
JSON
echo "Protection applied to $REPO@$BRANCH (required approvals: $APPROVALS)"
