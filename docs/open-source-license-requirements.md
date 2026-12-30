# Open Source License Requirements

This project includes third-party open source software through npm and Cargo dependencies.

## Distribution Requirements

When distributing this project (internal, TestFlight, enterprise, or public):

1. Include a project license file at the repository root (`LICENSE`).
2. Preserve copyright and license notices from all third-party dependencies.
3. Provide a third-party notices document with shipped builds.
4. Keep dependency license metadata available for audit.

## Third-Party Notices

At minimum, generate and keep a `THIRD_PARTY_NOTICES` file for each release build that includes:

- package/crate name
- version
- license identifier
- attribution text when required by license

## The Codex Adapter in the Bridge

The bridge program contains a copy of `@agentclientprotocol/codex-acp`, which is under the Apache License 2.0. The copy is in `services/rust-bridge/vendor/acp`:

- `codex-acp.mjs`: the adapter, unchanged
- `LICENSE`: its license
- `THIRD-PARTY-NOTICES.txt`: the notices of the packages that are bundled into it
- `agents.lock.json`: its version and checksum

Ship `LICENSE` and `THIRD-PARTY-NOTICES.txt` with every copy of the bridge program. The npm package contains the whole folder. Only `node scripts/update-acp-adapters.js` changes it.

The Claude adapter is not part of the package. `clawdex agents install claude` gets it from npm.

## Mermaid in the Native iOS App

`apps/ios/Clawdex/Resources/mermaid.min.js` is `dist/mermaid.min.js` of the npm package `mermaid` 13.0.0, unchanged, under the MIT License. Its license and its THIRD_PARTY_NOTICES are in `apps/ios/Clawdex/Settings/Licences.txt`, which the app shows in Settings. Update them together.

## Practical Policy

- Do not remove existing license headers from source files.
- Do not copy code/assets from external projects unless the license allows redistribution.
- If a dependency license is copyleft or has notice obligations, ensure notices are included before shipping.
- Re-run license checks whenever dependencies change.

## App Distribution Note

For mobile distributions, ensure the same third-party notices used for repository/release artifacts are also available for app review and legal compliance workflows.
