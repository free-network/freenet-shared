//! Prints the base58 code hash of the committed contract wasm.

fn main() {
    let code = freenet_stdlib::prelude::ContractCode::from(signed_shard_contract::CONTRACT_WASM);
    println!("{}", code.hash_str());
}
