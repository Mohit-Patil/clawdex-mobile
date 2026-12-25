# Contracts

What travels on the bridge's wires, as files. The bridge and the apps test against the same files, so neither side can change a shape alone.

| Folder | Content | For the tests of |
|---|---|---|
| `v2/` | The examples of `docs/bridge-protocol.md`: single frames (`name`, `direction`, `kind`, `frame`) and scenarios (`name`, `frames`), which also fix the order of the frames. | the bridge (`services/rust-bridge/tests/`) and the iOS app |
| `legacy/` | The same for `docs/legacy-contract.md`, the contract on `/rpc` that the released apps speak. | the bridge and `apps/mobile` |
| `acp/` | Recorded sessions with real agents: one JSON-RPC message per line, only what the agent wrote. Folders, model ids and model names are replaced; everything else is as it was sent. `<name>.golden.json` next to a recording says what the person did meanwhile and what the phone must show in the end. | the bridge |

The rule: a wire shape changes only together with its file, in one commit, and the commit message names the section of the contract. When a test fails here, the code is wrong unless the contract itself is meant to change.
