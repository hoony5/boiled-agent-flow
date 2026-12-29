use boiled_evidence_core::{execute, retrieval};
use proptest::prelude::*;
use serde_json::json;

proptest! {
    #[test]
    fn alias_and_stop_word_normalization_is_idempotent(
        word in "[a-z]{2,16}", padding in 1usize..5,
    ) {
        let padded = format!("{}{}{}", " ".repeat(padding), word.to_uppercase(), " ".repeat(padding));
        let invalid = format!("{}\0", word);
        // Query is fixed; the stop list suppresses it regardless of case.
        let terms = retrieval::terms("verify", &[padded, word.clone(), invalid], &[" VERIFY ".into()]).unwrap();
        let expected = if word == "verify" { vec![] } else { vec![word] };
        prop_assert_eq!(terms, expected);
    }

    #[test]
    fn mission_cannot_complete_with_missing_requirement_or_unverified_task(
        count in 1usize..64, missing in 0usize..64,
        omit in any::<bool>(), verified in any::<bool>(),
    ) {
        let acceptance: Vec<_> = (0..count).map(|n| format!("ac-{n}")).collect();
        let mut passed = acceptance.clone();
        if omit { passed.remove(missing % count); }
        // An unrelated receipt must not substitute for the missing requirement.
        passed.push("unrelated".into());
        let result = execute(json!({"op":"mission_progress","tasks":[{
            "stage":"review","acceptance":acceptance,"passed_ac":passed,"verified":verified
        }]})).unwrap();
        let complete = verified && !omit;
        prop_assert_eq!(&result["status"], if complete { "COMPLETE" } else { "INCOMPLETE" });
        prop_assert_eq!(&result["tasks"]["verified"], &json!(usize::from(complete)));
        prop_assert_eq!(&result["acceptance"]["remaining"], &json!(if complete { 0 } else { count }));
    }
}
