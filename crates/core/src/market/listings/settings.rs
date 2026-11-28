//! The market features' settings, kept under "market" in settings.json. Bad fields fall back to their defaults one by
//! one, like the rest of the file.

use serde_json::{Map, Value, json};

use super::deals::DealRules;

/// The deal threshold's range in the settings window (percent under the price).
pub const MIN_UNDER_RANGE: (u32, u32) = (5, 60);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarketSettings {
    /// Badges beside other players' shop rows (and the player's own: priced low / fair / high).
    pub badges: bool,
    /// A new deal pops up as a card...
    pub deal_popups: bool,
    /// ...with a short sound.
    pub deal_sound: bool,
    /// A deal makes at least this many mesos on the whole listing...
    pub min_profit: u64,
    /// ...and is at least this many percent under the price (NPC flips need only the profit).
    pub min_under_percent: u32,
    /// Upload the listings read and read the shared figures back (listings.maple.observer).
    pub share_listings: bool,
}

impl Default for MarketSettings {
    fn default() -> Self {
        Self {
            badges: true,
            deal_popups: true,
            deal_sound: true,
            min_profit: 10_000,
            min_under_percent: 15,
            share_listings: true,
        }
    }
}

impl MarketSettings {
    pub fn rules(&self) -> DealRules {
        DealRules { min_profit: self.min_profit as f64, min_under: self.min_under_percent as f64 / 100.0 }
    }

    /// The "market" object of settings.json (anything else: the defaults).
    pub fn from_value(value: Option<&Value>) -> Self {
        let mut settings = Self::default();
        let Some(raw) = value.and_then(Value::as_object) else { return settings };
        let flag = |key: &str| raw.get(key).and_then(Value::as_bool);
        for (key, field) in [
            ("badges", &mut settings.badges),
            ("deal_popups", &mut settings.deal_popups),
            ("deal_sound", &mut settings.deal_sound),
            ("share_listings", &mut settings.share_listings),
        ] {
            if let Some(v) = flag(key) {
                *field = v;
            }
        }
        if let Some(v) = raw.get("min_profit").and_then(Value::as_u64) {
            settings.min_profit = v;
        }
        if let Some(v) = raw.get("min_under_percent").and_then(Value::as_u64)
            && (MIN_UNDER_RANGE.0 as u64..=MIN_UNDER_RANGE.1 as u64).contains(&v)
        {
            settings.min_under_percent = v as u32;
        }
        settings
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("badges".into(), json!(self.badges));
        map.insert("deal_popups".into(), json!(self.deal_popups));
        map.insert("deal_sound".into(), json!(self.deal_sound));
        map.insert("min_profit".into(), json!(self.min_profit));
        map.insert("min_under_percent".into(), json!(self.min_under_percent));
        map.insert("share_listings".into(), json!(self.share_listings));
        Value::Object(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_bad_fields_fall_back() {
        let mine = MarketSettings {
            share_listings: false,
            min_profit: 50_000,
            min_under_percent: 25,
            ..MarketSettings::default()
        };
        assert_eq!(MarketSettings::from_value(Some(&mine.to_value())), mine);
        let odd = json!({"badges": "yes", "min_under_percent": 99, "min_profit": -3, "deal_sound": false});
        let read = MarketSettings::from_value(Some(&odd));
        assert_eq!(read, MarketSettings { deal_sound: false, ..MarketSettings::default() });
        assert_eq!(MarketSettings::from_value(None), MarketSettings::default());
        assert_eq!(MarketSettings::default().rules(), DealRules { min_profit: 10_000.0, min_under: 0.15 });
    }
}
