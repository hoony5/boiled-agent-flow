//! Host-parameterized lexical ranking. No job catalog or execution authority.
use crate::{common::*, retrieval};
use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeSet, sync::LazyLock};
static NAME_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new("[a-z0-9]+").unwrap());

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
fn words(name: &str) -> BTreeSet<String> {
    NAME_WORD
        .find_iter(&name.to_lowercase())
        .map(|m| m.as_str().to_owned())
        .collect()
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
    let mut out = Vec::new();
    for (index, hit) in i.hits.iter().enumerate() {
        let name = fields(hit, "skill_name")?;
        let same = i.owners.contains(name);
        if !i.cross_domain && i.has_job && !same {
            continue;
        }
        let matched = retrieval::matched(hit, &i.tokens)?;
        if matched.is_empty() {
            continue;
        }
        let name_tokens = words(name);
        let incompatible = !selected.is_empty()
            && name_tokens
                .intersection(&i.technologies)
                .any(|v| !selected.contains(v));
        if !same
            && (incompatible
                || matched.len() < 2
                || matched.iter().all(|v| i.weak_terms.contains(v)))
        {
            continue;
        }
        let headings: Vec<String> = decode(hit["heading_path"].clone())?;
        let title = format!("{} {}", name, headings.join(" ")).to_lowercase();
        let desc = fields(hit, "description")?.to_lowercase();
        let text = fields(hit, "content")?.to_lowercase();
        let base: i64 = i
            .tokens
            .iter()
            .map(|t| retrieval::weighted(t, &title, &desc, &text) as i64)
            .sum();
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
        let penalty = if !requested.is_empty()
            && name_tokens
                .intersection(&i.penalty_technologies)
                .any(|v| !allowed_penalty.contains(v))
        {
            8
        } else {
            0
        };
        out.push((
            base + bonus - penalty,
            fields(hit, "chunk_id")?.to_owned(),
            index,
            matched,
        ));
    }
    out.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    Ok(json!(out
        .into_iter()
        .map(|(score, _, index, matched)| json!({
        "index":index,"retrieval_score":score,"matched_terms":matched}))
        .collect::<Vec<_>>()))
}
