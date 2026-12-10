//! Host-parameterized lexical ranking. No job catalog or execution authority.
use crate::{common::*, retrieval};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ranking {
    hits: Vec<Value>,
    tokens: Vec<String>,
    owners: BTreeSet<String>,
    weak_terms: BTreeSet<String>,
    technologies: BTreeSet<String>,
    penalty_technologies: BTreeSet<String>,
    families: Vec<BTreeSet<String>>,
    dimensions: Vec<String>,
    phase_dimension: Option<String>,
    cross_domain: bool,
    has_job: bool,
}

fn expanded(selected: &BTreeSet<String>, families: &[BTreeSet<String>]) -> BTreeSet<String> {
    let mut result = selected.clone();
    for family in families {
        if !family.is_disjoint(selected) {
            result.extend(family.iter().cloned());
        }
    }
    result
}
fn tokens_in(tokens: &[String], vocabulary: &BTreeSet<String>) -> BTreeSet<String> {
    tokens
        .iter()
        .filter(|t| vocabulary.contains(*t))
        .cloned()
        .collect()
}
pub fn rank(i: Ranking) -> Result<Value> {
    require(
        i.hits.len() <= 512 && i.tokens.len() <= 33 && i.dimensions.len() <= 48,
        "skill_rank_budget_exceeded",
    )?;
    let selected = expanded(&tokens_in(&i.tokens, &i.technologies), &i.families);
    let requested = tokens_in(&i.tokens, &i.penalty_technologies);
    let allowed_penalty = expanded(&requested, &i.families);
    let scorer = retrieval::Scorer::new(&i.tokens);
    let mut name_flags = BTreeMap::new();
    let mut out = Vec::new();
    for (index, hit) in i.hits.iter().enumerate() {
        let name = fields(hit, "skill_name")?;
        let same = i.owners.contains(name);
        if !i.cross_domain && i.has_job && !same {
            continue;
        }
        let headings: Vec<String> = decode(hit["heading_path"].clone())?;
        // Keep the former matched() validation order, but normalize once.
        let text = fields(hit, "content")?.to_lowercase();
        let desc = fields(hit, "description")?.to_lowercase();
        let title = format!("{} {}", name, headings.join(" ")).to_lowercase();
        let (matched, _, base) = scorer.score(&title, &desc, &text);
        if matched.is_empty() {
            continue;
        }
        let (incompatible, penalized) = *name_flags.entry(name).or_insert_with(|| {
            let lower = name.to_lowercase();
            let mut incompatible = false;
            let mut penalized = false;
            for word in lower
                .split(|c: char| !c.is_ascii_lowercase() && !c.is_ascii_digit())
                .filter(|s| !s.is_empty())
            {
                incompatible |= !selected.is_empty()
                    && i.technologies.contains(word)
                    && !selected.contains(word);
                penalized |= !requested.is_empty()
                    && i.penalty_technologies.contains(word)
                    && !allowed_penalty.contains(word);
            }
            (incompatible, penalized)
        });
        if !same
            && (incompatible
                || matched.len() < 2
                || matched.iter().all(|v| i.weak_terms.contains(*v)))
        {
            continue;
        }
        let base = base as i64;
        let facets = hit["facets"]
            .as_object()
            .ok_or("skill_rank_facets_invalid")?;
        let bonus = 3 * i
            .dimensions
            .iter()
            .filter(|d| facets.contains_key(*d))
            .count() as i64
            + if i.has_job && same { 12 } else { 0 }
            + if i
                .phase_dimension
                .as_ref()
                .is_some_and(|d| facets.contains_key(d))
            {
                2
            } else {
                0
            };
        let penalty = if penalized { 8 } else { 0 };
        out.push((
            base + bonus - penalty,
            fields(hit, "chunk_id")?,
            index,
            matched,
        ));
    }
    out.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    Ok(Value::Array(
        out.into_iter()
            .map(|(score, _, index, matched)| {
                json!({
        "index":index,"retrieval_score":score,"matched_terms":matched})
            })
            .collect::<Vec<_>>(),
    ))
}
