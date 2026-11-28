//! meowdb.com's drop tables: which monsters drop an item, as its players confirmed and voted. maplestory.io has no
//! drop data. Read on demand for the open quest only: the quest's page links its items' pages (meowdb.com numbers
//! quests and monsters as the game does, items its own way), and each item's drops are one small JSON answer.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::config::MEOWDB;
use crate::market::catalog::key;

/// Bump when the saved drops change shape.
const STORE_VERSION: u64 = 1;

/// A monster that drops the item, with its net votes (more voted, more certain).
#[derive(Clone, Debug, PartialEq)]
pub struct Drop {
    pub mob: u32,
    pub score: f32,
}

/// The quest's page: the link players are given, and where its items' page numbers are found.
pub fn quest_url(quest: u32) -> String {
    format!("{MEOWDB}/quest-tracker/{quest}")
}

/// An item's drops, by meowdb.com's number for the item.
pub fn drops_url(item_page: u32) -> String {
    format!("{MEOWDB}/api/drops?itemId={item_page}")
}

/// The item pages a quest page links, by the name the link shows ("Blue Mushroom Cap" -> 363). The page also says
/// "Blue Mushroom Caps" in its prose: only names that are a whole link count, and the first page for a name.
pub fn item_pages(html: &str) -> HashMap<String, u32> {
    const LINK: &str = "href=\"/msclassic/item-db/";
    let mut pages = HashMap::new();
    let mut rest = html;
    while let Some(at) = rest.find(LINK) {
        rest = &rest[at + LINK.len()..];
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let (Ok(page), Some(after)) = (rest[..digits].parse::<u32>(), rest[digits..].strip_prefix("\">")) else {
            continue;
        };
        let Some(end) = after.find("</a>") else { continue };
        let name = unescape(after[..end].trim());
        if !name.is_empty() && !name.contains('<') {
            pages.entry(name).or_insert(page);
        }
    }
    pages
}

/// The page of the item named `name` (the game's name for it): as written, else by the same letters and digits,
/// else in the plural (a quest's page may only say "bring 20 Green Mushroom Caps").
pub fn page_for(pages: &HashMap<String, u32>, name: &str) -> Option<u32> {
    pages.get(name).copied().or_else(|| {
        let wanted = key(name);
        let plurals = [format!("{wanted}s"), format!("{wanted}es")];
        let by = |fits: &dyn Fn(&str) -> bool| pages.iter().filter(|(n, _)| fits(&key(n))).map(|(_, &page)| page).min();
        by(&|k| k == wanted).or_else(|| by(&|k| plurals.iter().any(|p| p == k)))
    })
}

/// The few entities a name can carry in meowdb.com's pages ("Teo&#x27;s").
fn unescape(text: &str) -> String {
    text.replace("&#x27;", "'").replace("&#39;", "'").replace("&quot;", "\"").replace("&amp;", "&")
}

/// `api/drops?itemId=`: the monsters players voted up (more up- than down-votes), best voted first.
pub fn parse_drops(bytes: &[u8]) -> Result<Vec<Drop>, String> {
    let raw: Value = serde_json::from_slice(bytes).map_err(|e| format!("bad JSON: {e}"))?;
    let entries = raw.get("drops").and_then(Value::as_array).ok_or("no drops list")?;
    let mut drops: Vec<Drop> = entries
        .iter()
        .filter_map(|d| {
            let mob = d.get("monsterId")?.as_u64()? as u32;
            let score = d.get("score").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            (score > 0.0).then_some(Drop { mob, score })
        })
        .collect();
    drops.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.mob.cmp(&b.mob)));
    Ok(drops)
}

/// Drops looked up, by the game's item id, with when (unix seconds): `{"version", "items": {"4000016": {"t", "drops":
/// [[mob, score]]}}}`.
pub fn drops_to_json(known: &HashMap<u32, (f64, Vec<Drop>)>) -> String {
    let items: serde_json::Map<String, Value> = known
        .iter()
        .map(|(item, (at, drops))| {
            let drops: Vec<Value> = drops.iter().map(|d| json!([d.mob, d.score])).collect();
            (item.to_string(), json!({"t": at, "drops": drops}))
        })
        .collect();
    json!({"version": STORE_VERSION, "items": items}).to_string()
}

pub fn drops_from_json(file: &str) -> HashMap<u32, (f64, Vec<Drop>)> {
    let Ok(raw) = serde_json::from_str::<Value>(file) else { return HashMap::new() };
    if raw.get("version").and_then(Value::as_u64) != Some(STORE_VERSION) {
        return HashMap::new();
    }
    let Some(Value::Object(items)) = raw.get("items") else { return HashMap::new() };
    items
        .iter()
        .filter_map(|(item, entry)| {
            let drops = entry.get("drops")?.as_array()?.iter().map(|pair| {
                let pair = pair.as_array()?;
                Some(Drop { mob: pair.first()?.as_u64()? as u32, score: pair.get(1)?.as_f64()? as f32 })
            });
            Some((item.parse().ok()?, (entry.get("t")?.as_f64()?, drops.collect::<Option<Vec<_>>>()?)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quest_page_names_its_item_pages() {
        let html = r#"<a class="x" href="/msclassic/item-db/363">Blue Mushroom Cap</a> bring 15
            <a href="/msclassic/item-db/363">Blue Mushroom Caps</a><a href="/msclassic/item-db/366">
            <img alt=""/></a><a href="/msclassic/item-db/366">Horny Mushroom Cap</a>
            <a href="/msclassic/item-db/9x">Broken</a><a href="/msclassic/item-db/12">Teo&#x27;s Comb</a>
            <a href="/msclassic/item-db/40">Blue Mushroom Cap</a>"#;
        let pages = item_pages(html);
        assert_eq!(pages.get("Blue Mushroom Cap"), Some(&363), "the first link for a name");
        assert_eq!(pages.get("Horny Mushroom Cap"), Some(&366));
        assert_eq!(pages.get("Teo's Comb"), Some(&12));
        assert_eq!(pages.len(), 4, "plural prose links are harmless extra names; an image link names nothing");
        assert_eq!(page_for(&pages, "Teos Comb"), Some(12));
        assert_eq!(page_for(&pages, "Horny Mushroom Cap"), Some(366));
        assert_eq!(page_for(&pages, "Red Mushroom Cap"), None);
        let plural = HashMap::from([("Green Mushroom Caps".to_string(), 360), ("Blue Snail Shells".to_string(), 349)]);
        assert_eq!(page_for(&plural, "Green Mushroom Cap"), Some(360), "a quest page may only say it in the plural");
        assert_eq!(page_for(&plural, "Blue Snail Shell"), Some(349));
        assert_eq!(page_for(&plural, "Green Mushroom"), None);
    }

    #[test]
    fn drops_keep_the_voted_up_best_first() {
        let answer = br#"{"drops": [{"id": 1, "monsterId": 16, "score": 42, "upvotes": 42.25},
            {"id": 2, "monsterId": 7, "score": -3}, {"id": 3, "monsterId": 19, "score": 50}, {"id": 4}],
            "isLoggedIn": false}"#;
        assert_eq!(parse_drops(answer).unwrap(), [Drop { mob: 19, score: 50.0 }, Drop { mob: 16, score: 42.0 }]);
        assert!(parse_drops(b"{\"code\": 1}").is_err());
        assert!(parse_drops(br#"{"drops": []}"#).unwrap().is_empty());
    }

    #[test]
    fn saved_drops_come_back() {
        let known =
            HashMap::from([(4_000_016, (1_761_600_000.0, vec![Drop { mob: 16, score: 42.0 }])), (5, (1.0, vec![]))]);
        assert_eq!(drops_from_json(&drops_to_json(&known)), known);
        assert!(drops_from_json(r#"{"version": 0, "items": {}}"#).is_empty());
    }

    #[test]
    fn urls() {
        assert_eq!(quest_url(10002), "https://meowdb.com/msclassic/quest-tracker/10002");
        assert_eq!(drops_url(363), "https://meowdb.com/msclassic/api/drops?itemId=363");
    }
}
