#![forbid(unsafe_code)]

//! Universal Tablet Protocol (UTP v0.1) core library.
//!
//! Provides:
//! - An $O(|T|)$ LL(1) line-prefixed parser and validator for the 5-field uniform frame.
//! - Deterministic canonicalization.
//! - Sexagesimal (Base-60) codec and quota calculation.
//! - `STS-360` cryptographic hash-chain sealing (`SHAKE256` squeezing 45 bytes / 360 bits).

pub mod base60;
pub mod error;
pub mod model;
pub mod parser;
pub mod seal;

pub use base60::{
    decode_bytes_fixed, decode_u64, encode_bytes_fixed, encode_u64_fixed, is_valid_handle60,
    is_valid_seal360, BASE60_ALPHABET,
};
pub use error::{UtpError, OP_ERR_PARSE, OP_ERR_REF};
pub use model::{
    resolve_ref_slice, Budget, Header, LineRange, RefItem, Role, Stance, StanceSummary, Step,
    Tablet, Verification,
};
pub use parser::parse_tablet;
pub use seal::{compute_sts360, Sts360Seal, GENESIS_STS360, HANDLE_60_LEN, SEAL_360_LEN};

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const SAMPLE_TABLET: &str = "\
T#042
H: P->C OP:12
B: Q:15/60 PRI:45/60
R: #f1 #t041[10..42]
P:
  1. ~#t041 REPORT_CONFLICT claimed_port=8080
  2. @ EXTRACT_TRAIT #f1
  3. ? CHECK_TIMEOUT retry_limit=2
S: cargo_test_pass + clippy_clean";

    #[test]
    fn parse_and_canonical_roundtrip() {
        let tablet = parse_tablet(SAMPLE_TABLET).expect("sample tablet must parse");
        assert_eq!(tablet.id, "042");
        assert_eq!(tablet.header.from, Role::P);
        assert_eq!(tablet.header.to, Role::C);
        assert_eq!(tablet.header.op, 12);
        assert_eq!(tablet.budget.quota, 15);
        assert_eq!(tablet.budget.priority, 45);
        assert_eq!(tablet.max_tokens_for_session(12_000), 3_000);
        assert_eq!(tablet.refs.len(), 2);
        assert_eq!(tablet.refs[0].id, "#f1");
        assert_eq!(tablet.refs[0].range, None);
        assert_eq!(tablet.refs[1].range, Some(LineRange { start: 10, end: 42 }));
        assert_eq!(tablet.steps.len(), 3);
        assert_eq!(
            tablet.stance_counts(),
            StanceSummary {
                asserted: 1,
                attributed: 1,
                open: 1,
            }
        );
        assert_eq!(tablet.verification.checks.len(), 2);
        assert_eq!(tablet.canonical(), SAMPLE_TABLET);

        let seal = compute_sts360(&tablet.canonical_unsigned(), GENESIS_STS360);
        assert_eq!(seal.seal_360.len(), SEAL_360_LEN);
        assert_eq!(seal.handle_60.len(), HANDLE_60_LEN);
        assert!(is_valid_seal360(&seal.seal_360));
        assert!(is_valid_handle60(&seal.handle_60));

        let signed = tablet.with_signature(seal.handle_60);
        let reparsed = parse_tablet(&signed.canonical()).expect("signed tablet must roundtrip");
        assert_eq!(reparsed, signed);
    }

    #[test]
    fn rejects_invalid_op_and_budget_and_verbs() {
        let bad_op = SAMPLE_TABLET.replace("OP:12", "OP:60");
        let err = parse_tablet(&bad_op).unwrap_err();
        assert_eq!(err.op_code(), OP_ERR_PARSE);

        let bad_q = SAMPLE_TABLET.replace("Q:15/60", "Q:00/60");
        let err = parse_tablet(&bad_q).unwrap_err();
        assert_eq!(err.op_code(), OP_ERR_PARSE);

        let bad_pri = SAMPLE_TABLET.replace("PRI:45/60", "PRI:61/60");
        let err = parse_tablet(&bad_pri).unwrap_err();
        assert_eq!(err.op_code(), OP_ERR_PARSE);

        let bad_verb = SAMPLE_TABLET.replace("EXTRACT_TRAIT", "extract_trait");
        let err = parse_tablet(&bad_verb).unwrap_err();
        assert_eq!(err.op_code(), OP_ERR_PARSE);

        let bad_range = SAMPLE_TABLET.replace("[10..42]", "[42..10]");
        let err = parse_tablet(&bad_range).unwrap_err();
        assert_eq!(err.op_code(), OP_ERR_PARSE);

        // Missing stance prefix must fail with OP:51
        let missing_stance = SAMPLE_TABLET.replace("2. @ EXTRACT_TRAIT", "2. EXTRACT_TRAIT");
        let err = parse_tablet(&missing_stance).unwrap_err();
        assert_eq!(err.op_code(), OP_ERR_PARSE);

        // Attribution '~' without a #<ref> handle must fail with OP:51
        let bare_tilde = SAMPLE_TABLET.replace("~#t041", "~");
        let err = parse_tablet(&bare_tilde).unwrap_err();
        assert_eq!(err.op_code(), OP_ERR_PARSE);
    }

    #[test]
    fn parses_compact_v02_review_tablet_example() {
        let compact = "\
T#15
H:R->C OP:42
B:Q:15/60 PRI:45/60
R:#T14 #f1[20..35]
P:
  1. ~#T14 REPORT_CONFLICT claimed_port=8080
  2. @ VERIFY_SRC #f1[20..35] expected_port=9090
  3. @ PATCH_CODE port=9090
S:LINT+RUN_TEST SIG:3a9Kp2mQ8x1";
        let tablet = parse_tablet(compact).expect("v0.2 review tablet must parse");
        assert_eq!(tablet.header.from, Role::R);
        assert_eq!(tablet.header.to, Role::C);
        assert_eq!(tablet.header.op, 42);
        assert_eq!(
            tablet.steps[0].stance,
            Stance::Attribute(RefItem {
                id: "#T14".to_owned(),
                range: None
            })
        );
        assert_eq!(tablet.steps[1].stance, Stance::Assert);
        assert_eq!(
            tablet.verification.signature.as_deref(),
            Some("3a9Kp2mQ8x1")
        );
    }

    #[test]
    fn resolve_ref_slice_bounds() {
        let content = "line1\nline2\nline3\nline4";
        let sliced = resolve_ref_slice("#f1", content, Some(LineRange { start: 2, end: 3 }))
            .expect("valid range");
        assert_eq!(sliced, "line2\nline3");

        let err =
            resolve_ref_slice("#f1", content, Some(LineRange { start: 2, end: 9 })).unwrap_err();
        assert_eq!(err.op_code(), OP_ERR_REF);
    }

    #[test]
    fn hash_chain_avalanche_sensitivity() {
        let t1 = parse_tablet(SAMPLE_TABLET).expect("valid");
        let t2 =
            parse_tablet(&SAMPLE_TABLET.replace("retry_limit=2", "retry_limit=3")).expect("valid");

        let s1 = compute_sts360(&t1.canonical_unsigned(), GENESIS_STS360);
        let s2 = compute_sts360(&t2.canonical_unsigned(), GENESIS_STS360);
        assert_ne!(s1.seal_360, s2.seal_360);
        assert_ne!(s1.handle_60, s2.handle_60);

        // Chaining sensitivity: identical tablet with different prev_seal produces different seal
        let s3 = compute_sts360(&t1.canonical_unsigned(), &s1.seal_360);
        assert_ne!(s1.seal_360, s3.seal_360);

        // Count differing chars (avalanche should alter the vast majority of 61 chars)
        let diffs = s1
            .seal_360
            .bytes()
            .zip(s2.seal_360.bytes())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            diffs > 40,
            "expected strong avalanche effect, got {diffs} differing chars"
        );
    }

    fn arb_role() -> impl Strategy<Value = Role> {
        prop_oneof![
            Just(Role::P),
            Just(Role::C),
            Just(Role::R),
            Just(Role::T),
            Just(Role::V),
            Just(Role::X),
        ]
    }

    fn arb_ref() -> impl Strategy<Value = RefItem> {
        (
            "[a-zA-Z0-9_-]{1,8}",
            prop::option::of((1usize..=500, 0usize..=200)),
        )
            .prop_map(|(name, range)| RefItem {
                id: format!("#{name}"),
                range: range.map(|(start, delta)| LineRange {
                    start,
                    end: start + delta,
                }),
            })
    }

    fn arb_stance() -> impl Strategy<Value = Stance> {
        prop_oneof![
            Just(Stance::Assert),
            arb_ref().prop_map(Stance::Attribute),
            Just(Stance::Open),
        ]
    }

    fn arb_step_data() -> impl Strategy<Value = (Stance, String, Option<String>)> {
        (
            arb_stance(),
            "[A-Z][A-Z_]{0,12}",
            prop::option::of("[a-zA-Z0-9_=#./:-]{1,24}"),
        )
    }

    fn arb_tablet() -> impl Strategy<Value = Tablet> {
        (
            "[a-zA-Z0-9_-]{1,10}",
            arb_role(),
            arb_role(),
            0u8..=59,
            1u8..=60,
            1u8..=60,
            prop::collection::vec(arb_ref(), 0..=4),
            prop::collection::vec(arb_step_data(), 1..=5),
            prop::collection::vec("[a-zA-Z0-9_=-]{1,16}", 1..=4),
            prop::option::of(any::<u64>()),
        )
            .prop_map(
                |(id, from, to, op, quota, priority, refs, step_data, checks, sig_seed)| {
                    let steps = step_data
                        .into_iter()
                        .enumerate()
                        .map(|(i, (stance, verb, args))| Step {
                            index: i + 1,
                            stance,
                            verb,
                            args,
                        })
                        .collect();
                    let signature = sig_seed.map(|v| {
                        let masked = v & ((1u64 << 60) - 1);
                        encode_u64_fixed(masked, HANDLE_60_LEN)
                    });
                    Tablet {
                        id,
                        header: Header { from, to, op },
                        budget: Budget { quota, priority },
                        refs,
                        steps,
                        verification: Verification { checks, signature },
                    }
                },
            )
    }

    proptest! {
        #[test]
        fn prop_tablet_roundtrip(tablet in arb_tablet()) {
            let canon = tablet.canonical();
            let parsed = parse_tablet(&canon).expect("canonical tablet must parse");
            prop_assert_eq!(parsed, tablet);
        }

        #[test]
        fn prop_base60_45_bytes_exact(bytes in proptest::array::uniform32(any::<u8>()), tail in proptest::array::uniform13(any::<u8>())) {
            let mut full = [0u8; 45];
            full[..32].copy_from_slice(&bytes);
            full[32..].copy_from_slice(&tail);

            let encoded = encode_bytes_fixed(&full, SEAL_360_LEN);
            prop_assert_eq!(encoded.len(), SEAL_360_LEN);
            let decoded: [u8; 45] = decode_bytes_fixed(&encoded).expect("must decode");
            prop_assert_eq!(decoded, full);
        }

        #[test]
        fn prop_base60_u64_60bit_exact(raw in any::<u64>()) {
            let val = raw & ((1u64 << 60) - 1);
            let encoded = encode_u64_fixed(val, HANDLE_60_LEN);
            prop_assert_eq!(encoded.len(), HANDLE_60_LEN);
            let decoded = decode_u64(&encoded).expect("must decode");
            prop_assert_eq!(decoded, val);
        }
    }
}
