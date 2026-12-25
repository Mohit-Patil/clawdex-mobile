# Contract fixtures

The integrator copies `design/final/fixtures/*.json` (the bridge contract's fixture files) into this folder at step 0.
The wire tests read them through `Fixtures.frame(_:)`. The folder is excluded from the target, so SwiftPM does not
treat the files as resources. When the bridge lands its own fixture folder in the repository, CI fails if the two differ.
