//! User settings and their JSON form. A missing, unreadable or partly invalid file never stops the app: bad
//! fields fall back to defaults one by one, unknown ones are ignored.

use serde_json::{Map, Value, json};

/// Win32 hotkey-control encoding: virtual key in the low byte, HOTKEYF_* modifiers (shift 1, ctrl 2, alt 4)
/// above it. Ctrl+Alt+M.
pub const DEFAULT_HOTKEY: u32 = ((0x02 | 0x04) << 8) | b'M' as u32;
pub const EXPAND_DELAY_RANGE_S: (f64, f64) = (0.0, 3.0);

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub launch_at_startup: bool,
    pub overlay_enabled: bool,
    /// 0 = no hotkey.
    pub toggle_hotkey: u32,
    /// How long the pointer rests on an item before the glance card expands.
    pub expand_delay_s: f64,
    /// Look for a newer release at start-up and daily.
    pub check_updates: bool,
    /// The status pill at the game's bottom-left: the Store Permit watcher's status, and hints about training (the EXP
    /// bar covered, the minimap closed).
    pub store_status_bar: bool,
    /// A Discord channel's webhook URL, where sold items are reported; empty = off.
    pub discord_webhook: String,
    /// A Telegram bot's `sendMessage` URL with its `chat_id`, which gets the same messages; empty = off. Without the
    /// chat until the player tests it after writing to the bot.
    pub telegram_webhook: String,
    /// The phone pairing key (`notify::phone`), from the QR code the player scanned; empty = off.
    pub phone_key: String,
    /// Tell about sold items (when a connector is set).
    pub notify_sales: bool,
    /// Tell when the store is detected open or closes.
    pub notify_store: bool,
    /// The training card's EXP rates over the game.
    pub training_card: bool,
    /// The training card's party quest stage and answers, on the quest's maps. Hidden until a real run has checked
    /// it (the stages were only tried on a drawn minimap): off, with no switch in the settings window or the tray.
    pub quest_helper: bool,
    /// Which corner of the game the training card sits in.
    pub training_corner: Corner,
    /// Where the player dragged the training card and the map drops panel (top-left as fractions of the game window;
    /// None: the corner, and beside the training card). Picking a corner puts both back.
    pub training_at: Option<(f32, f32)>,
    pub drops_at: Option<(f32, f32)>,
    /// Tell (on the status pill) when a quickslot potion falls under this many; 0 = never.
    pub potion_low: u32,
    /// The items whose buff ending plays a chime (names as the item list spells them, from `training::buffs::OFFERED`).
    pub buff_chime: Vec<String>,
}

/// The potion notice's number, as the settings window's slider steps it.
pub const POTION_LOW_RANGE: (u32, u32) = (0, 200);

/// A corner of the game window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

impl Corner {
    pub const ALL: [Self; 4] = [Self::TopLeft, Self::TopRight, Self::BottomLeft, Self::BottomRight];

    /// How settings.json spells it.
    pub fn key(self) -> &'static str {
        match self {
            Self::TopLeft => "top-left",
            Self::TopRight => "top-right",
            Self::BottomLeft => "bottom-left",
            Self::BottomRight => "bottom-right",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.key() == key)
    }

    /// How the settings window says it.
    pub fn name(self) -> &'static str {
        match self {
            Self::TopLeft => "Top left",
            Self::TopRight => "Top right",
            Self::BottomLeft => "Bottom left",
            Self::BottomRight => "Bottom right",
        }
    }

    pub fn is_top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight)
    }

    pub fn is_left(self) -> bool {
        matches!(self, Self::TopLeft | Self::BottomLeft)
    }

    /// The corner made of `top` and `left`.
    pub fn of(top: bool, left: bool) -> Self {
        match (top, left) {
            (true, true) => Self::TopLeft,
            (true, false) => Self::TopRight,
            (false, true) => Self::BottomLeft,
            (false, false) => Self::BottomRight,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            launch_at_startup: false,
            overlay_enabled: true,
            toggle_hotkey: DEFAULT_HOTKEY,
            expand_delay_s: 1.2,
            check_updates: true,
            store_status_bar: true,
            discord_webhook: String::new(),
            telegram_webhook: String::new(),
            phone_key: String::new(),
            notify_sales: true,
            notify_store: true,
            training_card: true,
            quest_helper: false,
            training_corner: Corner::default(),
            training_at: None,
            drops_at: None,
            potion_low: 0,
            buff_chime: Vec::new(),
        }
    }
}

/// A dragged card's place, `[x, y]` fractions of the game window (0..1); anything else is none.
fn fraction(value: Option<&Value>) -> Option<(f32, f32)> {
    let [x, y] = value?.as_array()?.as_slice() else { return None };
    let (x, y) = (x.as_f64()? as f32, y.as_f64()? as f32);
    ((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)).then_some((x, y))
}

impl Settings {
    pub fn from_json(text: &str) -> Self {
        let mut settings = Self::default();
        let Ok(Value::Object(raw)) = serde_json::from_str::<Value>(text) else { return settings };
        let flag = |key: &str| raw.get(key).and_then(Value::as_bool);
        if let Some(v) = flag("launch_at_startup") {
            settings.launch_at_startup = v;
        }
        if let Some(v) = flag("overlay_enabled") {
            settings.overlay_enabled = v;
        }
        if let Some(v) = flag("check_updates") {
            settings.check_updates = v;
        }
        if let Some(v) = flag("store_status_bar") {
            settings.store_status_bar = v;
        }
        if let Some(v) = flag("notify_sales") {
            settings.notify_sales = v;
        }
        if let Some(v) = flag("notify_store") {
            settings.notify_store = v;
        }
        if let Some(v) = flag("training_card") {
            settings.training_card = v;
        }
        if let Some(v) = flag("quest_helper") {
            settings.quest_helper = v;
        }
        // "map_drops" (0.2.x) is ignored: the panel opens from the EXP card's button now, never by itself.
        settings.training_at = fraction(raw.get("training_at"));
        settings.drops_at = fraction(raw.get("drops_at"));
        if let Some(corner) = raw.get("training_corner").and_then(Value::as_str).and_then(Corner::from_key) {
            settings.training_corner = corner;
        }
        if let Some(v) = raw.get("potion_low").and_then(Value::as_u64).filter(|&v| v <= u64::from(POTION_LOW_RANGE.1)) {
            settings.potion_low = v as u32;
        }
        if let Some(names) = raw.get("buff_chime").and_then(Value::as_array) {
            let offered = crate::training::buffs::OFFERED;
            settings.buff_chime =
                names.iter().filter_map(Value::as_str).filter(|n| offered.contains(n)).map(str::to_string).collect();
        }
        // Only a real Discord webhook is kept: anything else typed or pasted is dropped here, not later.
        if let Some(url) = raw.get("discord_webhook").and_then(Value::as_str)
            && let Some(valid) = crate::notify::discord::valid_webhook(url)
        {
            settings.discord_webhook = valid.to_string();
        }
        if let Some(url) = raw.get("telegram_webhook").and_then(Value::as_str)
            && let Some((token, chat)) = crate::notify::telegram::parse_webhook(url)
        {
            settings.telegram_webhook = crate::notify::telegram::webhook_url(token, chat);
        }
        if let Some(key) = raw.get("phone_key").and_then(Value::as_str)
            && let Some(valid) = crate::notify::phone::valid_key(key)
        {
            settings.phone_key = valid.to_string();
        }
        if let Some(v) = raw.get("toggle_hotkey").and_then(Value::as_u64).filter(|&v| v <= 0xFFFF) {
            settings.toggle_hotkey = v as u32;
        }
        if let Some(v) = raw.get("expand_delay_s").filter(|v| v.is_number()).and_then(Value::as_f64)
            && (EXPAND_DELAY_RANGE_S.0..=EXPAND_DELAY_RANGE_S.1).contains(&v)
        {
            settings.expand_delay_s = v;
        }
        settings
    }

    pub fn to_json(&self) -> String {
        let mut map = Map::new();
        map.insert("launch_at_startup".into(), json!(self.launch_at_startup));
        map.insert("overlay_enabled".into(), json!(self.overlay_enabled));
        map.insert("toggle_hotkey".into(), json!(self.toggle_hotkey));
        map.insert("expand_delay_s".into(), json!(self.expand_delay_s));
        map.insert("check_updates".into(), json!(self.check_updates));
        map.insert("store_status_bar".into(), json!(self.store_status_bar));
        map.insert("notify_sales".into(), json!(self.notify_sales));
        map.insert("notify_store".into(), json!(self.notify_store));
        map.insert("training_card".into(), json!(self.training_card));
        map.insert("quest_helper".into(), json!(self.quest_helper));
        map.insert("training_corner".into(), json!(self.training_corner.key()));
        for (key, at) in [("training_at", self.training_at), ("drops_at", self.drops_at)] {
            if let Some((x, y)) = at {
                map.insert(key.into(), json!([x, y]));
            }
        }
        map.insert("potion_low".into(), json!(self.potion_low));
        map.insert("buff_chime".into(), json!(self.buff_chime));
        map.insert("discord_webhook".into(), json!(self.discord_webhook));
        map.insert("telegram_webhook".into(), json!(self.telegram_webhook));
        map.insert("phone_key".into(), json!(self.phone_key));
        serde_json::to_string_pretty(&Value::Object(map)).unwrap_or_default()
    }
}

impl Settings {
    /// What the notification connectors are built from.
    pub fn notify(&self) -> crate::notify::NotifySettings {
        let (bot, chat) = crate::notify::telegram::parse_webhook(&self.telegram_webhook).unwrap_or_default();
        crate::notify::NotifySettings {
            discord_webhook: self.discord_webhook.clone(),
            telegram_bot: bot.to_string(),
            telegram_chat: chat,
            phone_key: self.phone_key.clone(),
            sales: self.notify_sales,
            store: self.notify_store,
        }
    }
}

/// "instantly" / "after 1.2 s": the expand delay as the settings window shows it.
pub fn delay_text(seconds: f64) -> String {
    if seconds <= 0.0 { "instantly".into() } else { format!("after {seconds:.1} s") }
}
