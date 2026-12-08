use boiled_evidence_core::retrieval;
use proptest::prelude::*;
use serde_json::{json, Value};

// Independent layer-by-layer oracle. Equal scores retain first-seen owner order.
fn reference(rows: &[(u16, i32)]) -> Vec<usize> {
    let best = rows.iter().map(|(_, score)| *score).max().unwrap_or(0);
    let threshold = 5.0_f64.max(best as f64 * 0.68);
    let mut owners: Vec<(u16, Vec<usize>)> = Vec::new();
    for (i, &(owner, score)) in rows.iter().enumerate() {
        if (score as f64) < threshold {
            continue;
        }
        match owners.iter_mut().find(|(key, _)| *key == owner) {
            Some((_, items)) => items.push(i),
            None => owners.push((owner, vec![i])),
        }
    }
    let mut result = Vec::new();
    for depth in 0..owners
        .iter()
        .map(|(_, items)| items.len())
        .max()
        .unwrap_or(0)
    {
        let mut layer: Vec<_> = owners
            .iter()
            .filter_map(|(_, items)| items.get(depth).copied())
            .collect();
        layer.sort_by_key(|&i| std::cmp::Reverse(rows[i].1));
        result.extend(layer);
    }
    result
}

proptest! {
    #[test]
    fn diversified_ranking_preserves_legacy_layer_and_tie_order(
        rows in prop::collection::vec((0u16..128, -20i32..100), 0..512)
    ) {
        let hits: Vec<Value> = rows.iter().map(|(owner,score)|
            json!({"owner":owner.to_string(),"score":score})).collect();
        prop_assert_eq!(retrieval::diversity(&hits,"score","owner").unwrap(),reference(&rows));
    }
}

#[test]
fn highly_skewed_groups_do_not_lose_candidates() {
    let rows: Vec<_> = (0..5000)
        .map(|i| (if i < 4000 { 0 } else { (i - 3999) as u16 }, 10))
        .collect();
    let hits: Vec<Value> = rows
        .iter()
        .map(|(owner, score)| json!({"owner":owner.to_string(),"score":score}))
        .collect();
    assert_eq!(
        retrieval::diversity(&hits, "score", "owner").unwrap(),
        reference(&rows)
    );
}
