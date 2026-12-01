# Contributing

Thanks for helping. Aperture is a small project; the rules below keep it safe and easy to review.

## Ground rules
- **Public repo, no secrets.** Never commit tokens, keys, real hostnames, IPs, VINs or real coordinates, in code,
  tests, fixtures, screenshots or PR text. Use the fake demo data (car "Demo", VIN `5YJ3E1EA0XF000000`, Austin, TX).
  Enable the pre-commit scan once: `git config core.hooksPath .githooks`.
- **`docs/API.md` is the contract** between `backend/` (Rust) and `web/` (React). Change it first.
- **Security issues:** report privately, see [SECURITY.md](SECURITY.md). Don't open a public issue.

## Workflow
1. Open an issue for anything non-trivial, or just send a small PR.
2. Branch from `main`; never push to it. `main` is protected: changes land by pull request with passing CI.
3. Every PR is reviewed (an automated first pass plus the maintainer) and must pass all required checks.
4. Squash-merge; keep history linear.

## Tests (required for new behavior)
New features and bug fixes come with tests, and CI must pass:
- Backend: `cd backend && scripts/test-db.sh up` (throwaway Postgres), then `cargo clippy --all-targets -- -D warnings`
  and `cargo test`. Parsers of untrusted input should also get a fuzz target in `backend/fuzz/`.
- Web: `cd web && pnpm lint && pnpm test`. UI work can run on demo data with `pnpm dev:mock`.

Changes to the network policy, `.github/workflows/`, `deny.toml` or `security/` get extra scrutiny (see
[CODEOWNERS](.github/CODEOWNERS)).

## License
Contributions are under the project's [MIT license](LICENSE).
