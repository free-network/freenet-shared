use super::*;
use ed25519_dalek::SigningKey;

fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn p(sk: &SigningKey, name: &str) -> Vec<u8> {
    params(&sk.verifying_key(), name).unwrap()
}

fn validate(params: Vec<u8>, state: Vec<u8>) -> Result<ValidateResult, ContractError> {
    SignedShardContract::validate_state(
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
        SignedShardContract::update_state(Parameters::from(params), State::from(current), data)?;
    Ok(modification.unwrap_valid().into_bytes())
}

fn summarize(params: &[u8], state: &[u8]) -> Vec<u8> {
    SignedShardContract::summarize_state(
        Parameters::from(params.to_vec()),
        State::from(state.to_vec()),
    )
    .unwrap()
    .into_bytes()
}

fn delta(params: &[u8], state: &[u8], summary: &[u8]) -> Vec<u8> {
    SignedShardContract::get_state_delta(
        Parameters::from(params.to_vec()),
        State::from(state.to_vec()),
        StateSummary::from(summary.to_vec()),
    )
    .unwrap()
    .into_bytes()
}

fn is_err<T>(r: Result<T, ContractError>) -> bool {
    r.is_err()
}

// --- validate_state ---

#[test]
fn valid_state() {
    let sk = key(1);
    let state = sign_state(&sk, "t/0", 7, b"payload").unwrap();
    assert!(matches!(
        validate(p(&sk, "t/0"), state),
        Ok(ValidateResult::Valid)
    ));
}

#[test]
fn valid_state_empty_payload() {
    let sk = key(1);
    let state = sign_state(&sk, "manifest", 1, b"").unwrap();
    assert_eq!(state.len(), STATE_HEADER_LEN);
    assert!(validate(p(&sk, "manifest"), state).is_ok());
}

#[test]
fn state_layout() {
    let sk = key(1);
    let state = sign_state(&sk, "x", 0x0102030405060708, b"abc").unwrap();
    assert_eq!(&state[..8], &[1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(&state[STATE_HEADER_LEN..], b"abc");
}

#[test]
fn signed_by_other_key() {
    let state = sign_state(&key(2), "t/0", 1, b"payload").unwrap();
    assert!(is_err(validate(p(&key(1), "t/0"), state)));
}

#[test]
fn tampered_payload() {
    let sk = key(1);
    let mut state = sign_state(&sk, "t/0", 1, b"payload").unwrap();
    *state.last_mut().unwrap() ^= 1;
    assert!(is_err(validate(p(&sk, "t/0"), state)));
}

#[test]
fn tampered_version() {
    let sk = key(1);
    let mut state = sign_state(&sk, "t/0", 1, b"payload").unwrap();
    state[7] = 2;
    assert!(is_err(validate(p(&sk, "t/0"), state)));
}

#[test]
fn tampered_signature() {
    let sk = key(1);
    let mut state = sign_state(&sk, "t/0", 1, b"payload").unwrap();
    state[8] ^= 1;
    assert!(is_err(validate(p(&sk, "t/0"), state)));
}

#[test]
fn wrong_shard_name() {
    let sk = key(1);
    let state = sign_state(&sk, "t/0", 1, b"payload").unwrap();
    assert!(is_err(validate(p(&sk, "t/1"), state)));
}

#[test]
fn state_too_short() {
    let sk = key(1);
    assert!(is_err(validate(p(&sk, "t/0"), vec![])));
    assert!(is_err(validate(
        p(&sk, "t/0"),
        vec![0; STATE_HEADER_LEN - 1]
    )));
}

#[test]
fn payload_at_cap_is_valid() {
    let sk = key(1);
    let payload = vec![0xab; MAX_PAYLOAD_LEN];
    let state = sign_state(&sk, "d/0", 1, &payload).unwrap();
    assert!(validate(p(&sk, "d/0"), state).is_ok());
}

#[test]
fn oversize_payload() {
    let sk = key(1);
    let payload = vec![0; MAX_PAYLOAD_LEN + 1];
    assert!(is_err(sign_state(&sk, "d/0", 1, &payload)));

    // Hand-built oversize state with a genuine signature is still rejected.
    let params = p(&sk, "d/0");
    let sig = {
        use ed25519_dalek::Signer;
        sk.sign(&signed_message(&params, 1, &payload))
    };
    let mut state = 1u64.to_be_bytes().to_vec();
    state.extend_from_slice(&sig.to_bytes());
    state.extend_from_slice(&payload);
    assert!(is_err(validate(params, state)));
}

#[test]
fn bad_params() {
    let sk = key(1);
    let state = sign_state(&sk, "t/0", 1, b"x").unwrap();
    let vk = sk.verifying_key().to_bytes();

    // Key only, no name.
    assert!(is_err(validate(vk.to_vec(), state.clone())));
    // Too short for a key.
    assert!(is_err(validate(vec![1; 16], state.clone())));
    // Name too long.
    let mut long = vk.to_vec();
    long.extend_from_slice(&[b'a'; MAX_SHARD_NAME_LEN + 1]);
    assert!(is_err(validate(long, state.clone())));
    // Name not UTF-8.
    let mut bad_utf8 = vk.to_vec();
    bad_utf8.extend_from_slice(&[0xff, 0xfe]);
    assert!(is_err(validate(bad_utf8, state)));
}

#[test]
fn shard_name_limits_in_params() {
    let vk = key(1).verifying_key();
    assert!(params(&vk, "").is_err());
    assert!(params(&vk, &"a".repeat(MAX_SHARD_NAME_LEN)).is_ok());
    assert!(params(&vk, &"a".repeat(MAX_SHARD_NAME_LEN + 1)).is_err());
    // 64 bytes of multi-byte UTF-8 is fine; the limit is in bytes.
    assert!(params(&vk, &"é".repeat(MAX_SHARD_NAME_LEN / 2)).is_ok());
    assert!(params(&vk, &"é".repeat(MAX_SHARD_NAME_LEN / 2 + 1)).is_err());
}

#[test]
fn weak_publisher_key_rejected() {
    // The identity point is a small-order (weak) key; verify_strict rejects it.
    let mut identity = [0u8; 32];
    identity[0] = 1;
    let mut params = identity.to_vec();
    params.extend_from_slice(b"t/0");
    let mut state = 1u64.to_be_bytes().to_vec();
    state.extend_from_slice(&[0; 64]);
    assert!(is_err(validate(params, state)));
}

// --- update_state / merge ---

#[test]
fn higher_version_wins() {
    let sk = key(1);
    let params = p(&sk, "t/0");
    let v1 = sign_state(&sk, "t/0", 1, b"old").unwrap();
    let v2 = sign_state(&sk, "t/0", 2, b"new").unwrap();

    let r = update(
        params.clone(),
        v1.clone(),
        vec![UpdateData::State(v2.clone().into())],
    );
    assert_eq!(r.unwrap(), v2);

    // An older update leaves the current state as it is.
    let r = update(
        params.clone(),
        v2.clone(),
        vec![UpdateData::State(v1.clone().into())],
    );
    assert_eq!(r.unwrap(), v2);

    // Several updates in one call: the highest wins regardless of order.
    let v3 = sign_state(&sk, "t/0", 3, b"newest").unwrap();
    let r = update(
        params,
        v1,
        vec![
            UpdateData::State(v3.clone().into()),
            UpdateData::State(v2.into()),
        ],
    );
    assert_eq!(r.unwrap(), v3);
}

#[test]
fn same_state_is_noop() {
    let sk = key(1);
    let v1 = sign_state(&sk, "t/0", 1, b"x").unwrap();
    let r = update(
        p(&sk, "t/0"),
        v1.clone(),
        vec![UpdateData::State(v1.clone().into())],
    );
    assert_eq!(r.unwrap(), v1);
}

#[test]
fn tie_keeps_larger_signature() {
    let sk = key(1);
    let params = p(&sk, "t/0");
    let a = sign_state(&sk, "t/0", 5, b"aaa").unwrap();
    let b = sign_state(&sk, "t/0", 5, b"bbb").unwrap();
    let (lo, hi) = if a[8..STATE_HEADER_LEN] < b[8..STATE_HEADER_LEN] {
        (a, b)
    } else {
        (b, a)
    };
    // Commutative: same winner whichever side is current.
    let r1 = update(
        params.clone(),
        lo.clone(),
        vec![UpdateData::State(hi.clone().into())],
    );
    let r2 = update(params, hi.clone(), vec![UpdateData::State(lo.into())]);
    assert_eq!(r1.unwrap(), hi);
    assert_eq!(r2.unwrap(), hi);
}

#[test]
fn update_with_bad_signature_fails() {
    let sk = key(1);
    let v1 = sign_state(&sk, "t/0", 1, b"x").unwrap();
    let forged = sign_state(&key(2), "t/0", 9, b"evil").unwrap();
    assert!(is_err(update(
        p(&sk, "t/0"),
        v1,
        vec![UpdateData::State(forged.into())]
    )));
}

#[test]
fn update_from_other_shard_fails() {
    let sk = key(1);
    let v1 = sign_state(&sk, "t/0", 1, b"x").unwrap();
    let other = sign_state(&sk, "t/1", 9, b"y").unwrap();
    assert!(is_err(update(
        p(&sk, "t/0"),
        v1,
        vec![UpdateData::State(other.into())]
    )));
}

#[test]
fn update_from_empty_state() {
    let sk = key(1);
    let v1 = sign_state(&sk, "t/0", 1, b"x").unwrap();
    let r = update(
        p(&sk, "t/0"),
        vec![],
        vec![UpdateData::State(v1.clone().into())],
    );
    assert_eq!(r.unwrap(), v1);
    // Nothing to merge into nothing.
    assert!(is_err(update(p(&sk, "t/0"), vec![], vec![])));
    assert!(is_err(update(
        p(&sk, "t/0"),
        vec![],
        vec![UpdateData::Delta(Vec::new().into())]
    )));
}

#[test]
fn delta_is_applied_as_full_state() {
    let sk = key(1);
    let v1 = sign_state(&sk, "t/0", 1, b"x").unwrap();
    let v2 = sign_state(&sk, "t/0", 2, b"y").unwrap();
    let r = update(
        p(&sk, "t/0"),
        v1.clone(),
        vec![UpdateData::Delta(v2.clone().into())],
    );
    assert_eq!(r.unwrap(), v2);
    // An empty delta changes nothing.
    let r = update(
        p(&sk, "t/0"),
        v1.clone(),
        vec![UpdateData::Delta(Vec::new().into())],
    );
    assert_eq!(r.unwrap(), v1);
    // StateAndDelta: both are candidates.
    let v3 = sign_state(&sk, "t/0", 3, b"z").unwrap();
    let r = update(
        p(&sk, "t/0"),
        v1,
        vec![UpdateData::StateAndDelta {
            state: v2.into(),
            delta: v3.clone().into(),
        }],
    );
    assert_eq!(r.unwrap(), v3);
}

#[test]
fn related_updates_rejected() {
    let sk = key(1);
    let v1 = sign_state(&sk, "t/0", 1, b"x").unwrap();
    let r = update(
        p(&sk, "t/0"),
        v1.clone(),
        vec![UpdateData::RelatedState {
            related_to: ContractInstanceId::new([0; 32]),
            state: v1.into(),
        }],
    );
    assert!(is_err(r));
}

// --- summarize / delta ---

#[test]
fn summary_is_version() {
    let sk = key(1);
    let params = p(&sk, "t/0");
    let v = sign_state(&sk, "t/0", 0xdead_beef, b"x").unwrap();
    assert_eq!(summarize(&params, &v), 0xdead_beefu64.to_be_bytes());
    assert!(summarize(&params, &[]).is_empty());
}

#[test]
fn summary_delta_round_trip() {
    let sk = key(1);
    let params = p(&sk, "t/0");
    let v1 = sign_state(&sk, "t/0", 1, b"old").unwrap();
    let v2 = sign_state(&sk, "t/0", 2, b"new").unwrap();

    // Peer holding v1 summarizes; we hold v2 and send the full state.
    let theirs = summarize(&params, &v1);
    let d = delta(&params, &v2, &theirs);
    assert_eq!(d, v2);
    // Applying the delta on their side yields our state.
    let merged = update(
        params.clone(),
        v1.clone(),
        vec![UpdateData::Delta(d.into())],
    )
    .unwrap();
    assert_eq!(merged, v2);

    // Peer is up to date or ahead: empty delta.
    assert!(delta(&params, &v2, &summarize(&params, &v2)).is_empty());
    assert!(delta(&params, &v1, &summarize(&params, &v2)).is_empty());
    // Peer has nothing: full state.
    assert_eq!(delta(&params, &v1, &[]), v1);
    // We have nothing: empty delta.
    assert!(delta(&params, &[], &theirs).is_empty());
}

#[test]
fn malformed_summary_rejected() {
    let sk = key(1);
    let params = p(&sk, "t/0");
    let v1 = sign_state(&sk, "t/0", 1, b"x").unwrap();
    let r = SignedShardContract::get_state_delta(
        Parameters::from(params),
        State::from(v1),
        StateSummary::from(vec![1, 2, 3]),
    );
    assert!(r.is_err());
}

// --- publisher helpers ---

#[test]
fn params_layout() {
    let sk = key(1);
    let params = p(&sk, "t/42");
    assert_eq!(&params[..32], sk.verifying_key().as_bytes());
    assert_eq!(&params[32..], b"t/42");
    let parsed = ShardParams::parse(&params).unwrap();
    assert_eq!(parsed.shard_name, "t/42");
    assert_eq!(parsed.publisher, sk.verifying_key());
}

#[test]
fn keys_match_stdlib() {
    let params = p(&key(1), "manifest");
    let ck = contract_key(&params);
    assert_eq!(*ck.id(), instance_id(CONTRACT_WASM, &params));
    let from_hash =
        ContractKey::from_params(ck.encoded_code_hash(), Parameters::from(params.clone())).unwrap();
    assert_eq!(from_hash.id(), ck.id());
    // Different shard name, different instance.
    assert_ne!(
        instance_id(CONTRACT_WASM, &params),
        instance_id(CONTRACT_WASM, &p(&key(1), "t/0"))
    );
}
