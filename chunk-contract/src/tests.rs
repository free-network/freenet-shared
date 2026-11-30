use super::*;

const KIND: u8 = 7;

fn p(state: &[u8]) -> Vec<u8> {
    params_for(state, KIND).1
}

fn validate(params: Vec<u8>, state: Vec<u8>) -> Result<ValidateResult, ContractError> {
    ChunkContract::validate_state(
        Parameters::from(params),
        State::from(state),
        RelatedContracts::default(),
    )
}

fn update(
    params: Vec<u8>,
    current: Vec<u8>,
    data: Vec<UpdateData<'static>>,
) -> Result<Vec<u8>, ContractError> {
    let modification =
        ChunkContract::update_state(Parameters::from(params), State::from(current), data)?;
    Ok(modification.unwrap_valid().into_bytes())
}

fn summarize(params: &[u8], state: &[u8]) -> Vec<u8> {
    ChunkContract::summarize_state(
        Parameters::from(params.to_vec()),
        State::from(state.to_vec()),
    )
    .unwrap()
    .into_bytes()
}

fn delta(params: &[u8], state: &[u8], summary: &[u8]) -> Vec<u8> {
    ChunkContract::get_state_delta(
        Parameters::from(params.to_vec()),
        State::from(state.to_vec()),
        StateSummary::from(summary.to_vec()),
    )
    .unwrap()
    .into_bytes()
}

// --- validate_state ---

#[test]
fn valid_state() {
    let state = b"chunk content".to_vec();
    assert!(matches!(
        validate(p(&state), state),
        Ok(ValidateResult::Valid)
    ));
}

#[test]
fn tampered_state() {
    let state = b"chunk content".to_vec();
    let params = p(&state);
    let mut tampered = state.clone();
    tampered[0] ^= 1;
    assert!(validate(params.clone(), tampered).is_err());
    // Truncated or extended content is rejected too.
    assert!(validate(params.clone(), state[..state.len() - 1].to_vec()).is_err());
    let mut longer = state;
    longer.push(0);
    assert!(validate(params, longer).is_err());
}

#[test]
fn wrong_hash_in_params() {
    let state = b"abc".to_vec();
    let mut params = p(&state);
    params[0] ^= 1;
    assert!(validate(params, state).is_err());
}

#[test]
fn kind_is_opaque() {
    let state = b"abc".to_vec();
    for kind in [0, 1, 0x7f, 0xff] {
        let (_, params) = params_for(&state, kind);
        assert!(validate(params, state.clone()).is_ok());
    }
}

#[test]
fn wrong_params_length() {
    let state = b"abc".to_vec();
    let params = p(&state);
    assert!(validate(params[..CONTENT_HASH_LEN].to_vec(), state.clone()).is_err());
    let mut long = params.clone();
    long.push(0);
    assert!(validate(long, state.clone()).is_err());
    assert!(validate(Vec::new(), state.clone()).is_err());
    // A params error also fails updates.
    assert!(update(
        params[..CONTENT_HASH_LEN].to_vec(),
        state.clone(),
        vec![UpdateData::State(state.into())]
    )
    .is_err());
}

#[test]
fn empty_state_rejected() {
    let (_, params) = params_for(&[], KIND);
    assert!(validate(params, Vec::new()).is_err());
}

#[test]
fn state_at_cap_is_valid() {
    let state = vec![0xab; MAX_STATE_LEN];
    assert!(validate(p(&state), state).is_ok());
}

#[test]
fn oversize_state_rejected() {
    // Matching hash, but one byte over the cap.
    let state = vec![0xab; MAX_STATE_LEN + 1];
    assert!(validate(p(&state), state.clone()).is_err());
    let (_, params) = params_for(&state, KIND);
    assert!(update(params, Vec::new(), vec![UpdateData::State(state.into())]).is_err());
}

// --- update_state ---

#[test]
fn update_with_identical_state_is_noop() {
    let state = b"chunk".to_vec();
    let r = update(
        p(&state),
        state.clone(),
        vec![UpdateData::State(state.clone().into())],
    );
    assert_eq!(r.unwrap(), state);
}

#[test]
fn update_with_invalid_state_fails() {
    let state = b"chunk".to_vec();
    let r = update(
        p(&state),
        state.clone(),
        vec![UpdateData::State(b"other".to_vec().into())],
    );
    assert!(matches!(r, Err(ContractError::InvalidUpdateWithInfo { .. })));
    // One bad candidate among good ones still fails the whole update.
    let r = update(
        p(&state),
        state.clone(),
        vec![
            UpdateData::State(state.clone().into()),
            UpdateData::Delta(b"other".to_vec().into()),
        ],
    );
    assert!(r.is_err());
    // An empty full state is invalid, not a no-op.
    let r = update(
        p(&state),
        state.clone(),
        vec![UpdateData::State(Vec::new().into())],
    );
    assert!(r.is_err());
}

#[test]
fn update_from_empty_state() {
    let state = b"chunk".to_vec();
    let r = update(
        p(&state),
        Vec::new(),
        vec![UpdateData::State(state.clone().into())],
    );
    assert_eq!(r.unwrap(), state);
    // Nothing to merge into nothing.
    assert!(update(p(&state), Vec::new(), vec![]).is_err());
    assert!(update(
        p(&state),
        Vec::new(),
        vec![UpdateData::Delta(Vec::new().into())]
    )
    .is_err());
}

#[test]
fn delta_is_applied_as_full_state() {
    let state = b"chunk".to_vec();
    let r = update(
        p(&state),
        Vec::new(),
        vec![UpdateData::Delta(state.clone().into())],
    );
    assert_eq!(r.unwrap(), state);
    // An empty delta changes nothing.
    let r = update(
        p(&state),
        state.clone(),
        vec![UpdateData::Delta(Vec::new().into())],
    );
    assert_eq!(r.unwrap(), state);
    // StateAndDelta: both are checked.
    let r = update(
        p(&state),
        Vec::new(),
        vec![UpdateData::StateAndDelta {
            state: state.clone().into(),
            delta: state.clone().into(),
        }],
    );
    assert_eq!(r.unwrap(), state);
    let r = update(
        p(&state),
        Vec::new(),
        vec![UpdateData::StateAndDelta {
            state: state.clone().into(),
            delta: b"bad".to_vec().into(),
        }],
    );
    assert!(r.is_err());
}

#[test]
fn related_updates_rejected() {
    let state = b"chunk".to_vec();
    let r = update(
        p(&state),
        state.clone(),
        vec![UpdateData::RelatedState {
            related_to: ContractInstanceId::new([0; 32]),
            state: state.into(),
        }],
    );
    assert!(r.is_err());
}

// --- summarize / delta ---

#[test]
fn summary_delta_round_trip() {
    let state = b"chunk".to_vec();
    let params = p(&state);

    assert_eq!(summarize(&params, &state), SUMMARY_HELD);
    assert!(summarize(&params, &[]).is_empty());

    // Peer has nothing: it gets the full state, and applying it yields ours.
    let d = delta(&params, &state, &summarize(&params, &[]));
    assert_eq!(d, state);
    let merged = update(params.clone(), Vec::new(), vec![UpdateData::Delta(d.into())]).unwrap();
    assert_eq!(merged, state);

    // Peer has it: empty delta, which applies as a no-op.
    let d = delta(&params, &state, &summarize(&params, &state));
    assert!(d.is_empty());
    let merged = update(params.clone(), state.clone(), vec![UpdateData::Delta(d.into())]).unwrap();
    assert_eq!(merged, state);

    // We have nothing: empty delta.
    assert!(delta(&params, &[], &[]).is_empty());
    assert!(delta(&params, &[], SUMMARY_HELD).is_empty());
}

#[test]
fn malformed_summary_rejected() {
    let state = b"chunk".to_vec();
    for summary in [vec![0], vec![2], vec![1, 1]] {
        let r = ChunkContract::get_state_delta(
            Parameters::from(p(&state)),
            State::from(state.clone()),
            StateSummary::from(summary),
        );
        assert!(r.is_err());
    }
}

// --- publisher helpers ---

#[test]
fn params_layout() {
    let state = b"chunk".to_vec();
    let (hash, params) = params_for(&state, 0x42);
    assert_eq!(hash, *blake3::hash(&state).as_bytes());
    assert_eq!(params.len(), PARAMS_LEN);
    assert_eq!(&params[..CONTENT_HASH_LEN], &hash);
    assert_eq!(params[CONTENT_HASH_LEN], 0x42);
    assert_eq!(params, super::params(&hash, 0x42));
    assert_eq!(
        ChunkParams::parse(&params).unwrap(),
        ChunkParams {
            content_hash: hash,
            kind: 0x42
        }
    );
}

#[test]
fn keys_match_stdlib() {
    let params = p(b"chunk");
    let ck = contract_key(&params);
    assert_eq!(*ck.id(), instance_id(CONTRACT_WASM, &params));
    assert_eq!(
        *ck.id(),
        ContractInstanceId::from_params_and_code(
            Parameters::from(params.clone()),
            ContractCode::from(CONTRACT_WASM)
        )
    );
    let from_hash =
        ContractKey::from_params(ck.encoded_code_hash(), Parameters::from(params.clone())).unwrap();
    assert_eq!(from_hash.id(), ck.id());
    // Same content, different kind: different instance.
    let (_, other_kind) = params_for(b"chunk", KIND + 1);
    assert_ne!(
        instance_id(CONTRACT_WASM, &params),
        instance_id(CONTRACT_WASM, &other_kind)
    );
    // Different content: different instance.
    assert_ne!(
        instance_id(CONTRACT_WASM, &params),
        instance_id(CONTRACT_WASM, &p(b"other"))
    );
}
