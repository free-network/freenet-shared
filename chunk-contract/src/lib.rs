//! An immutable, content-addressed blob ("chunk").
//!
//! Parameters: `[content_hash: 32 bytes][kind: u8]`, exactly 33 bytes.
//! `content_hash` is the BLAKE3 hash of the state. `kind` is opaque to the
//! contract; publishers use it to tell chunk kinds apart (and it gives equal
//! content under different kinds different keys).
//!
//! State: any bytes, 1..=4 MiB, whose BLAKE3 hash is `content_hash`. Since the
//! parameters pin the hash, a contract instance has exactly one valid state.
//!
//! Merging: every valid incoming state is necessarily the current one, so an
//! update is a no-op that returns the current state (or the incoming one if
//! there is no current state yet). An invalid incoming state is an error.
//! A delta is applied exactly like a full state; an empty delta is a no-op.
//!
//! Summary: `[1]` if the state is held, empty if not. Delta: empty if the
//! other side has a state (it can only be this one), otherwise the full state.

use freenet_stdlib::prelude::*;

/// Length of the BLAKE3 content hash at the start of the params.
pub const CONTENT_HASH_LEN: usize = 32;
/// Params are the content hash followed by one `kind` byte.
pub const PARAMS_LEN: usize = CONTENT_HASH_LEN + 1;
/// Maximum state length in bytes (4 MiB, as in signed-shard-contract).
pub const MAX_STATE_LEN: usize = 4 * 1024 * 1024;
/// Summary of a peer that holds the (only possible) state.
pub const SUMMARY_HELD: &[u8] = &[1];

/// Parsed contract parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkParams {
    pub content_hash: [u8; CONTENT_HASH_LEN],
    pub kind: u8,
}

impl ChunkParams {
    pub fn parse(params: &[u8]) -> Result<Self, ContractError> {
        if params.len() != PARAMS_LEN {
            return Err(ContractError::Other(format!(
                "Parameters must be a {CONTENT_HASH_LEN}-byte content hash followed by a kind byte ({PARAMS_LEN} bytes), got {} bytes",
                params.len()
            )));
        }
        Ok(Self {
            content_hash: params[..CONTENT_HASH_LEN]
                .try_into()
                .expect("32 bytes"),
            kind: params[CONTENT_HASH_LEN],
        })
    }

    /// Checks that `state` is this chunk's content.
    pub fn verify(&self, state: &[u8]) -> Result<(), ContractError> {
        if state.is_empty() {
            return Err(ContractError::Other("State must not be empty".to_string()));
        }
        if state.len() > MAX_STATE_LEN {
            return Err(ContractError::Other(format!(
                "State is {} bytes, maximum is {MAX_STATE_LEN}",
                state.len()
            )));
        }
        if blake3::hash(state).as_bytes() != &self.content_hash {
            return Err(ContractError::Other(
                "State does not match the content hash in the parameters".to_string(),
            ));
        }
        Ok(())
    }
}

fn summary_held(summary: &[u8]) -> Result<bool, ContractError> {
    match summary {
        [] => Ok(false),
        s if s == SUMMARY_HELD => Ok(true),
        s => Err(ContractError::Other(format!(
            "Summary must be empty or [1], got {} bytes",
            s.len()
        ))),
    }
}

pub struct ChunkContract;

#[contract]
impl ContractInterface for ChunkContract {
    fn validate_state(
        parameters: Parameters<'static>,
        state: State<'static>,
        _related: RelatedContracts<'static>,
    ) -> Result<ValidateResult, ContractError> {
        ChunkParams::parse(parameters.as_ref())?.verify(state.as_ref())?;
        Ok(ValidateResult::Valid)
    }

    fn update_state(
        parameters: Parameters<'static>,
        state: State<'static>,
        data: Vec<UpdateData<'static>>,
    ) -> Result<UpdateModification<'static>, ContractError> {
        let chunk = ChunkParams::parse(parameters.as_ref())?;

        let mut candidates: Vec<&[u8]> = Vec::with_capacity(data.len() + 1);
        for update in &data {
            match update {
                UpdateData::State(s) => candidates.push(s.as_ref()),
                // An empty delta means "you already have it"; see get_state_delta.
                UpdateData::Delta(d) => {
                    if !d.as_ref().is_empty() {
                        candidates.push(d.as_ref())
                    }
                }
                UpdateData::StateAndDelta { state, delta } => {
                    candidates.push(state.as_ref());
                    if !delta.as_ref().is_empty() {
                        candidates.push(delta.as_ref());
                    }
                }
                UpdateData::RelatedState { .. }
                | UpdateData::RelatedDelta { .. }
                | UpdateData::RelatedStateAndDelta { .. } => {
                    return Err(ContractError::InvalidUpdateWithInfo {
                        reason: "chunk-contract has no related contracts".to_string(),
                    });
                }
                // UpdateData is #[non_exhaustive]; reject kinds we don't know.
                _ => {
                    return Err(ContractError::InvalidUpdateWithInfo {
                        reason: "Unsupported update kind".to_string(),
                    });
                }
            }
        }

        // Every candidate must be valid; a valid one equals the content.
        for candidate in &candidates {
            chunk
                .verify(candidate)
                .map_err(|e| ContractError::InvalidUpdateWithInfo {
                    reason: e.to_string(),
                })?;
        }

        // The stored state was validated when it was stored.
        if !state.as_ref().is_empty() {
            return Ok(UpdateModification::valid(state));
        }
        match candidates.first() {
            Some(c) => Ok(UpdateModification::valid(State::from(c.to_vec()))),
            None => Err(ContractError::InvalidUpdateWithInfo {
                reason: "No current state and no non-empty update".to_string(),
            }),
        }
    }

    fn summarize_state(
        _parameters: Parameters<'static>,
        state: State<'static>,
    ) -> Result<StateSummary<'static>, ContractError> {
        if state.as_ref().is_empty() {
            Ok(StateSummary::from(Vec::new()))
        } else {
            Ok(StateSummary::from(SUMMARY_HELD.to_vec()))
        }
    }

    fn get_state_delta(
        _parameters: Parameters<'static>,
        state: State<'static>,
        summary: StateSummary<'static>,
    ) -> Result<StateDelta<'static>, ContractError> {
        if state.as_ref().is_empty() || summary_held(summary.as_ref())? {
            Ok(StateDelta::from(Vec::new()))
        } else {
            Ok(StateDelta::from(state.as_ref().to_vec()))
        }
    }
}

/// Helpers for publishers (native only).
#[cfg(any(feature = "publisher", test))]
mod publisher {
    use super::*;

    /// The committed, reproducibly built contract wasm (see `build-wasm.sh`).
    pub const CONTRACT_WASM: &[u8] = include_bytes!("../chunk_contract.wasm");

    /// Contract parameters for the chunk with `content_hash` and `kind`.
    pub fn params(content_hash: &[u8; CONTENT_HASH_LEN], kind: u8) -> Vec<u8> {
        let mut params = Vec::with_capacity(PARAMS_LEN);
        params.extend_from_slice(content_hash);
        params.push(kind);
        params
    }

    /// Content hash and contract parameters for `state` as a chunk of `kind`.
    /// Does not check the size limits; the contract rejects an empty or
    /// oversize state (see [`MAX_STATE_LEN`]).
    pub fn params_for(state: &[u8], kind: u8) -> ([u8; CONTENT_HASH_LEN], Vec<u8>) {
        let hash = *blake3::hash(state).as_bytes();
        (hash, params(&hash, kind))
    }

    /// Instance id of the contract given its wasm and parameters.
    pub fn instance_id(wasm: &[u8], params: &[u8]) -> ContractInstanceId {
        ContractInstanceId::from_params_and_code(Parameters::from(params), ContractCode::from(wasm))
    }

    /// Full key (instance id + code hash) for `params` under [`CONTRACT_WASM`].
    pub fn contract_key(params: &[u8]) -> ContractKey {
        ContractKey::from_params_and_code(
            Parameters::from(params),
            ContractCode::from(CONTRACT_WASM),
        )
    }
}

#[cfg(any(feature = "publisher", test))]
pub use publisher::*;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
