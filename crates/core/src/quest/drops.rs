//! Who drops a quest's item: NiaDB's drop lists (the map drops panel's data, `drops::meowdb`, per monster) turned
//! around, by item. NiaDB numbers monsters its own way; a monster is matched to the quest data's by name and level,
//! as the drops panel matches the map helper's (`meowdb::find`).

use std::collections::HashMap;

use super::MobName;
use crate::drops::meowdb::Monster;
use crate::market::catalog::key;

/// A drop as NiaDB lists it: the game's item ID and OSMLib's reference rate a kill.
pub type ItemRate = (u32, Option<f64>);

/// An item's droppers given the quest data's monsters; None while NiaDB's lists are still coming in.
pub type DroppersOf<'a> = dyn Fn(u32, &HashMap<u32, MobName>) -> Option<Vec<Drop>> + 'a;

/// A monster (the quest data's id) that drops the item, with OSMLib's reference rate when NiaDB's page shows one.
#[derive(Clone, Debug, PartialEq)]
pub struct Drop {
    pub mob: u32,
    pub rate: Option<f64>,
}

/// The quest data's monster for one of NiaDB's: the same name and level, else the only one of that name.
pub fn quest_mob(monster: &Monster, mobs: &HashMap<u32, MobName>) -> Option<u32> {
    let name = key(&monster.name);
    let named: Vec<&MobName> = mobs.values().filter(|m| key(&m.name) == name).collect();
    let same_level = named.iter().filter(|m| m.level == Some(monster.level)).map(|m| m.id).min();
    same_level.or_else(|| (named.len() == 1).then(|| named[0].id))
}

/// The monsters dropping `item`, by NiaDB's lists (`known`: each monster with its drops as (item, rate)). The surest
/// first: the highest rate, then those without one; a monster the quest data lacks is left out (it spawns nowhere
/// the guide could send the player).
pub fn droppers(item: u32, known: &[(&Monster, Vec<ItemRate>)], mobs: &HashMap<u32, MobName>) -> Vec<Drop> {
    let mut found: Vec<Drop> = Vec::new();
    for (monster, drops) in known {
        let Some(&(_, rate)) = drops.iter().find(|(i, _)| *i == item) else { continue };
        let Some(mob) = quest_mob(monster, mobs) else { continue };
        match found.iter_mut().find(|d| d.mob == mob) {
            Some(d) => {
                d.rate = match (d.rate, rate) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                }
            }
            None => found.push(Drop { mob, rate }),
        }
    }
    found.sort_by(|a, b| b.rate.unwrap_or(-1.0).total_cmp(&a.rate.unwrap_or(-1.0)).then(a.mob.cmp(&b.mob)));
    found
}

/// About how many kills `remaining` more of an item take at `rate` a kill (rounded up).
pub fn kills_for(remaining: u32, rate: f64) -> Option<u32> {
    (rate > 0.0 && remaining > 0).then(|| (f64::from(remaining) / rate.min(1.0)).ceil() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monster(id: u32, name: &str, level: u32) -> Monster {
        Monster { id, name: name.into(), level, hp: 100, exp: 10 }
    }

    #[test]
    fn an_item_names_its_droppers_surest_first() {
        let mobs: HashMap<u32, MobName> =
            [(16, "Blue Mushroom", 20), (19, "Horny Mushroom", 22), (20, "Zombie Mushroom", 24)]
                .map(|(id, name, level)| (id, MobName { id, name: name.into(), level: Some(level) }))
                .into();
        let (blue, horny, zombie, ghost) = (
            monster(300, "Blue Mushroom", 20),
            monster(301, "Horny Mushroom", 22),
            monster(302, "Zombie Mushroom", 99),
            monster(303, "Ghost Stump", 30),
        );
        let known = vec![
            (&blue, vec![(4_000_016, Some(0.6))]),
            (&horny, vec![(4_000_016, None), (4_000_019, Some(0.5))]),
            (&zombie, vec![(4_000_016, Some(0.7))]),
            (&ghost, vec![(4_000_016, Some(0.9))]),
        ];
        let found = droppers(4_000_016, &known, &mobs);
        assert_eq!(
            found,
            [Drop { mob: 20, rate: Some(0.7) }, Drop { mob: 16, rate: Some(0.6) }, Drop { mob: 19, rate: None }],
            "a lone name at another level still counts; a monster the quest data lacks does not"
        );
        assert!(droppers(4_031_000, &known, &mobs).is_empty());
        assert_eq!(kills_for(15, 0.6), Some(25));
        assert_eq!(kills_for(0, 0.6), None);
        assert_eq!(kills_for(3, 2.0), Some(3), "a rate over 1 is every kill");
    }
}
