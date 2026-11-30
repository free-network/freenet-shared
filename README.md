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
`3YLUY3XmarRjKX5hZkTYDcbcXUhUGbxcTiSTjKLb7zEB`.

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
