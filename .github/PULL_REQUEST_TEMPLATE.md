## Description

<!-- Describe the changes introduced by this PR. What problem does it solve, and how? -->

## Related Issue

<!-- Link related issues using: Refs #123, Fixes #123, or Closes #123 -->

## Type of Change

<!-- Select the options that apply: -->

- [ ] Bug fix (non-breaking change fixing an issue)
- [ ] New feature (non-breaking change adding functionality)
- [ ] UI / UX enhancement (sidebar, i18n PL/EN, theme updates)
- [ ] Rust Core / Security (Credential Vault, FS Guard, Sandbox, Supervisor)
- [ ] Engine / Agent / Dreaming / RAG improvement
- [ ] Documentation update
- [ ] CI / Build tooling update

## Checklist

- [ ] `pnpm build && pnpm typecheck` succeeds without errors
- [ ] `pnpm test` (Vitest + `cargo test`) passes
- [ ] `pnpm lint` (ESLint + `cargo clippy --all-targets -- -D warnings`) passes with zero errors
- [ ] Bilingual UI strings (`PL` / `EN`) added for any user-facing text
- [ ] No sensitive credentials, hardcoded secrets, or user tokens included
- [ ] UTF-8 without BOM encoding preserved across modified files
- [ ] `CHANGELOG.md` updated (if applicable)
- [ ] `README.md` / `ReadmePL.md` updated (if new user-facing functionality was introduced)
