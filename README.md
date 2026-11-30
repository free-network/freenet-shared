# freenet-shared

Shared tools and contracts for working with freenet apps

# Using this in your repo

Config example (deploy.toml in workspace root of your repo):

```toml
[project]
id = "my-project-id"

# Static apps 
[app]
type = "static"
folder = "my-webroot"

# Dioxus apps
[app]
type = "dioxus"
package-id = "my-ui"
```

Install tool globally (run from this repo)

```
cargo install --path deploy-tool
```

Run initial-web-deploy (run from your repo, will create the keys and web-container-contract):

```
deploy-tool initial-web-deploy
```

Deploy your ap:

```
deploy-tool deploy
```

# signed-shard-contract

A contract holding one publisher-signed, versioned blob. Params are
`publisher_vk (32 bytes) ‖ shard_name (1..=64 bytes UTF-8)`; state is
`[version u64 BE][ed25519 signature 64B][payload ≤ 4 MiB]`, signed over
`params ‖ version ‖ payload`. The highest version wins; equal versions are
ordered by signature, then payload. See `signed-shard-contract/src/lib.rs`.

The wasm is committed (`signed-shard-contract/signed_shard_contract.wasm`)
because changing it moves every shard's key. Current code hash:
`8ZyomK9qgCFGavjjT45q9oCvb7NVstpQPdKWvFKvMvyv`.

```
signed-shard-contract/build-wasm.sh          # rebuild (pinned nix toolchain), print code hash
signed-shard-contract/build-wasm.sh --check  # fail if the committed wasm differs from a rebuild
```

Publishers depend on it natively:

```toml
signed-shard-contract = { git = "https://github.com/free-network/freenet-shared", default-features = false, features = ["publisher"] }
```

which provides `params`, `sign_state`, `instance_id`, `contract_key` and
`CONTRACT_WASM`.

# chunk-contract

An immutable, content-addressed blob. Params are exactly 33 bytes:
`content_hash (32 bytes, BLAKE3 of the state) ‖ kind (u8)`; `kind` is opaque
to the contract (publisher-defined). The only valid state is the one whose
BLAKE3 hash is `content_hash`, 1 byte to 4 MiB. An update with that same state
is a no-op; anything else is rejected. Summary is `[1]` when the state is held
(empty when not); the delta is empty if the other side holds it, otherwise the
full state. See `chunk-contract/src/lib.rs`.

The wasm is committed (`chunk-contract/chunk_contract.wasm`) because changing
it moves every chunk's key. Current code hash:
`Gbex8Wq2neZHeFv5nGdiDnvKSWvyQHimqphvEtrx2A6d`.

```
chunk-contract/build-wasm.sh          # rebuild (pinned nix toolchain), print code hash
chunk-contract/build-wasm.sh --check  # fail if the committed wasm differs from a rebuild
```

Publishers depend on it natively:

```toml
chunk-contract = { git = "https://github.com/free-network/freenet-shared", default-features = false, features = ["publisher"] }
```

which provides `params`, `params_for`, `instance_id`, `contract_key`,
`CONTRACT_WASM` and the constants (`CONTENT_HASH_LEN`, `PARAMS_LEN`,
`MAX_STATE_LEN`, `SUMMARY_HELD`).
