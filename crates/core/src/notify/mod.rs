//! Notifications: things that happened (for now, an item sold in the player's Store Permit) sent out through
//! connectors. A connector turns a batch of notifications into plain HTTP requests; sending them is the platform's
//! (the Windows app's thread, the browser's `fetch`), so everything here is pure and testable, and a new connector
//! is one more type implementing `Connector` and one more field in the settings.

pub mod announce;
pub mod discord;
pub mod pairing;
pub mod phone;
pub mod picture;
pub mod storebook;
pub mod telegram;

/// What happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notification {
    /// One of the player's items sold.
    Sale(Sale),
    /// The player's store was detected open, or closed.
    Store(StoreChange),
    /// A starred item listed at or under the player's price (`market::listings::alerts`).
    PriceAlert(PriceAlert),
}

pub use crate::market::listings::alerts::AlertHit as PriceAlert;

/// A price alert in words: the headline ("Ilbi Throwing-Stars at 2,400,000") and where and against what
/// ("Your price: 2,500,000 · 1 listed · in Stars and more stars · ch 5, room 12"). Plain text: each connector escapes
/// it its own way.
pub fn alert_words(alert: &PriceAlert) -> (String, String) {
    let headline = format!("{} at {}", alert.item, grouped(alert.each as i64));
    let mut detail = vec![format!("Your price: {}", grouped(alert.at_most as i64))];
    if let Some(quantity) = alert.quantity.filter(|&q| q > 1) {
        detail.push(format!("{} listed", grouped(quantity as i64)));
    }
    match &alert.shop {
        Some(shop) => detail.push(format!("in {shop}")),
        None if alert.shared => detail.push("seen by another MapleLens player".into()),
        None => {}
    }
    let place = match (alert.channel, alert.room) {
        (Some(channel), Some(room)) => Some(format!("ch {channel}, room {room}")),
        (Some(channel), None) => Some(format!("ch {channel}")),
        (None, Some(room)) => Some(format!("room {room}")),
        (None, None) => None,
    };
    detail.extend(place);
    (headline, detail.join(" · "))
}

/// A store opening (found open) or closing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoreChange {
    pub opened: bool,
    /// Whose store it is, when the name was read.
    pub owner: Option<String>,
    /// The meso counter, when it was read.
    pub balance: Option<i64>,
}

/// A sale and what is known around it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sale {
    pub item: String,
    pub buyer: String,
    pub quantity: u64,
    /// What the store received for it (the meso counter's gain), when known.
    pub mesos: Option<i64>,
    /// The game's (MapleStory Classic's) item id.
    pub item_id: Option<u64>,
    /// The item's picture on maplestory.io: its own id, or found by name when it has none (`picture::Pictures`).
    pub picture: Option<u64>,
    /// The player whose store it is.
    pub store: Option<String>,
    /// The store's meso counter after it, when known.
    pub balance: Option<i64>,
}

/// A picture of an item (maplestory.io's Classic data, the public service the map helper uses too; no key).
pub fn item_icon_url(item_id: u64) -> String {
    format!("{}/item/{item_id}/icon", crate::config::ITEM_API)
}

/// The item the test messages' example sale shows (Pet Food, sold by NPCs: the same id in every version's data).
pub const EXAMPLE_ITEM: (&str, u64) = ("Pet Food", 2_120_000);

/// 1234567 -> "1,234,567".
pub fn grouped(number: i64) -> String {
    let digits: Vec<char> = number.unsigned_abs().to_string().chars().collect();
    // Groups of three from the right.
    let mut groups: Vec<String> = digits.rchunks(3).map(|g| g.iter().collect()).collect();
    groups.reverse();
    let out = groups.join(",");
    if number < 0 { format!("-{out}") } else { out }
}

/// One HTTP POST with a JSON body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub url: String,
    pub body: String,
    /// What to send instead if the service refuses this one (a message with a picture it could not fetch: the same
    /// message as text).
    pub fallback: Option<Box<Request>>,
}

/// Where notifications can go.
pub trait Connector: Send {
    /// For logs and the settings window ("Discord").
    fn name(&self) -> &'static str;

    /// The requests that deliver `batch` (one message may carry several notifications, so a burst of sales does not
    /// run into the service's rate limit).
    fn requests(&self, batch: &[Notification], unix_now: f64) -> Vec<Request>;

    /// A one-off request to check the connector works, sent when the player asks for a test; it names the player's
    /// store when `owner` is known, like every message.
    fn test_request(&self, owner: Option<&str>, unix_now: f64) -> Request;
}

/// What the player configured: one field per connector, empty or false when off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotifySettings {
    /// A Discord channel's webhook URL; empty = off.
    pub discord_webhook: String,
    /// A Telegram bot's token; empty = off.
    pub telegram_bot: String,
    /// The chat the bot writes to, found once the player wrote to it; 0 = not yet.
    pub telegram_chat: i64,
    /// The phone pairing key (`phone::valid_key`); empty = off.
    pub phone_key: String,
    /// Tell about sold items.
    pub sales: bool,
    /// Tell when the store is detected open or closes.
    pub store: bool,
}

impl NotifySettings {
    /// Whether the player asked to hear about this.
    pub fn allows(&self, notification: &Notification) -> bool {
        match notification {
            Notification::Sale(_) => self.sales,
            Notification::Store(_) => self.store,
            // Starring an item is the asking.
            Notification::PriceAlert(_) => true,
        }
    }
}

/// The connectors the settings switch on.
pub fn connectors(settings: &NotifySettings) -> Vec<Box<dyn Connector>> {
    let mut found: Vec<Box<dyn Connector>> = Vec::new();
    if let Some(discord) = discord::Discord::new(&settings.discord_webhook) {
        found.push(Box::new(discord));
    }
    if let Some(telegram) = telegram::Telegram::new(&settings.telegram_bot, settings.telegram_chat) {
        found.push(Box::new(telegram));
    }
    if let Some(phone) = phone::Phone::new(&settings.phone_key) {
        found.push(Box::new(phone));
    }
    found
}

/// A service's answer to a request, in words for the player (never with the URL: its token is a secret).
pub fn refusal(service: &str, status: u16) -> String {
    match (service, status) {
        ("Telegram", 401 | 404) => "Telegram does not know that bot token (revoked?)".into(),
        ("Telegram", 403) => "The bot may not write there: send it /start (or add it to the group) again".into(),
        ("Telegram", 400) => "Telegram cannot find that chat: Clear, then Paste the token again".into(),
        ("Phone", 404) => "No phone is paired: press Connect and scan the code with your phone".into(),
        ("Phone", 410) => "This pairing was removed: press Connect to pair a phone again".into(),
        ("Phone", 502) => "The phones' push service did not answer: try again in a moment".into(),
        (_, 401 | 404) => format!("{service} says that webhook does not exist (deleted?)"),
        _ => format!("{service} answered HTTP {status}"),
    }
}

/// How long a service that refused for going too fast asks us to wait, in seconds: Discord says `retry_after`,
/// Telegram `parameters.retry_after`.
pub fn retry_after(answer: &str) -> Option<f64> {
    let answer: serde_json::Value = serde_json::from_str(answer).ok()?;
    answer["retry_after"].as_f64().or_else(|| answer["parameters"]["retry_after"].as_f64())
}

/// `unix` seconds as an ISO-8601 UTC time ("2026-10-25T13:33:31Z"): what Discord's embeds take.
pub fn iso_utc(unix: f64) -> String {
    let seconds = unix.max(0.0) as i64;
    let (year, month, day) = crate::market::time::date_from_days(seconds.div_euclid(86_400));
    let of_day = seconds.rem_euclid(86_400);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", of_day / 3600, of_day / 60 % 60, of_day % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn price_alerts_say_what_for_how_much_and_where() {
        let alert = PriceAlert {
            item: "Ilbi Throwing-Stars".into(),
            item_id: 2_070_006,
            each: 2_400_000,
            at_most: 2_500_000,
            quantity: Some(1),
            shop: Some("Stars".into()),
            channel: Some(5),
            room: Some(12),
            shared: false,
        };
        let (headline, detail) = alert_words(&alert);
        assert_eq!(headline, "Ilbi Throwing-Stars at 2,400,000");
        assert_eq!(detail, "Your price: 2,500,000 · in Stars · ch 5, room 12");
        let shared = PriceAlert { shop: None, room: None, quantity: None, shared: true, ..alert };
        assert_eq!(alert_words(&shared).1, "Your price: 2,500,000 · seen by another MapleLens player · ch 5");
        let note = Notification::PriceAlert(shared);
        assert!(NotifySettings::default().allows(&note), "a starred item is the asking");
        let discord = discord::Discord::new("https://discord.com/api/webhooks/1/abc").unwrap();
        let body: serde_json::Value =
            serde_json::from_str(&discord.requests(std::slice::from_ref(&note), 0.0)[0].body).unwrap();
        assert_eq!(body["embeds"][0]["title"], "Ilbi Throwing-Stars at 2,400,000");
        let telegram = telegram::Telegram::new("123456789:AAFakeTokenForTests_abcdefghijklmnop-Q", 7).unwrap();
        assert!(telegram.requests(std::slice::from_ref(&note), 0.0)[0].url.ends_with("/sendPhoto"));
        let phone = phone::Phone::new("AbCdEfGhIjKlMnOp.qRsTuVwXyZ0123456789-_ab").unwrap();
        let body: serde_json::Value = serde_json::from_str(&phone.requests(&[note], 0.0)[0].body).unwrap();
        assert_eq!(
            (body["title"].as_str(), body["tag"].as_str()),
            (Some("Ilbi Throwing-Stars at 2,400,000"), Some("alert-2070006"))
        );
    }

    #[test]
    fn numbers_are_grouped() {
        assert_eq!(
            [grouped(0), grouped(999), grouped(1_000), grouped(39_311), grouped(-1_234_567)],
            ["0", "999", "1,000", "39,311", "-1,234,567"]
        );
    }

    #[test]
    fn times_are_iso() {
        assert_eq!(iso_utc(0.0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(1_761_399_211.0), "2025-10-25T13:33:31Z");
    }

    #[test]
    fn only_configured_connectors_exist() {
        assert!(connectors(&NotifySettings::default()).is_empty());
        let on = NotifySettings {
            discord_webhook: "https://discord.com/api/webhooks/1/abc".into(),
            sales: true,
            store: true,
            ..NotifySettings::default()
        };
        assert_eq!(connectors(&on).iter().map(|c| c.name()).collect::<Vec<_>>(), ["Discord"]);
        let token = "123456789:AAFakeTokenForTests_abcdefghijklmnop-Q".to_string();
        let unlinked = NotifySettings { telegram_bot: token.clone(), ..on.clone() };
        assert_eq!(connectors(&unlinked).len(), 1, "a bot is only used once its chat is known");
        let both = NotifySettings { telegram_bot: token, telegram_chat: 111, ..on };
        assert_eq!(connectors(&both).iter().map(|c| c.name()).collect::<Vec<_>>(), ["Discord", "Telegram"]);
        let phone = NotifySettings {
            phone_key: "AbCdEfGhIjKlMnOp.qRsTuVwXyZ0123456789-_ab".into(),
            ..NotifySettings::default()
        };
        assert_eq!(connectors(&phone).iter().map(|c| c.name()).collect::<Vec<_>>(), ["Phone"]);
        assert_eq!(refusal("Phone", 404), "No phone is paired: press Connect and scan the code with your phone");
        assert_eq!(refusal("Phone", 410), "This pairing was removed: press Connect to pair a phone again");
    }

    #[test]
    fn refusals_are_in_words_and_waits_are_found() {
        assert_eq!(refusal("Discord", 404), "Discord says that webhook does not exist (deleted?)");
        assert_eq!(refusal("Telegram", 401), "Telegram does not know that bot token (revoked?)");
        assert_eq!(refusal("Telegram", 500), "Telegram answered HTTP 500");
        assert_eq!(retry_after(r#"{"retry_after": 1.5}"#), Some(1.5));
        assert_eq!(retry_after(r#"{"ok":false,"error_code":429,"parameters":{"retry_after":5}}"#), Some(5.0));
        assert_eq!(retry_after("busy"), None);
    }
}
