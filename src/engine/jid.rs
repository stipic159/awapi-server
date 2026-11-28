#![allow(dead_code)]

use whatsapp_rust::Jid;
use whatsapp_rust::client::Client;

use crate::error::ApiError;

// E.164-совместимые границы для «голого» номера.
// Должно совпадать с is_phone_number, чтобы parse_target_jid и is_phone_number
// не расходились (раньше: parse_target_jid("1") = Ok, is_phone_number("1") = false).
const MIN_PHONE_DIGITS: usize = 7;
const MAX_PHONE_DIGITS: usize = 15;

/// Parses either a full WhatsApp JID (`...@s.whatsapp.net`, `...@g.us`, `...@lid`)
/// or a bare phone number (`79991234567`, `+7 999 123-45-67`) into a `Jid`.
pub fn parse_target_jid(raw: &str) -> Result<Jid, ApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest("target jid cannot be empty".into()));
    }

    if trimmed.contains('@') {
        // Legacy-сервер @c.us нормализуем в @s.whatsapp.net ДО parse,
        // потому что Jid::parse такой server, скорее всего, не примет.
        if let Some(stem) = trimmed.strip_suffix("@c.us") {
            return format!("{stem}@s.whatsapp.net")
                .parse::<Jid>()
                .map_err(|e| ApiError::BadRequest(format!("invalid legacy jid '{trimmed}': {e}")));
        }
        trimmed
            .parse::<Jid>()
            .map_err(|e| ApiError::BadRequest(format!("invalid jid '{trimmed}': {e}")))
    } else {
        let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
        if !(MIN_PHONE_DIGITS..=MAX_PHONE_DIGITS).contains(&digits.len()) {
            return Err(ApiError::BadRequest(format!(
                "invalid phone number '{trimmed}': expected {MIN_PHONE_DIGITS}..={MAX_PHONE_DIGITS} digits, got {}",
                digits.len()
            )));
        }
        format!("{digits}@s.whatsapp.net")
            .parse::<Jid>()
            .map_err(|e| ApiError::BadRequest(format!("invalid phone jid '{digits}': {e}")))
    }
}

/// Resolves a sender JID to a phone number string if known.
///
/// - `@s.whatsapp.net` → user part as-is
/// - `@lid` → lookup через `whatsapp-rust`'s `lid_pn` cache; берём только user,
///   даже если поле `phone_number` внутри — это `Jid`.
/// - `@g.us`, `status@broadcast`, `@newsletter`, `@bot` и пр. → `None`.
pub async fn resolve_sender_pn(client: &Client, sender: &Jid) -> Option<String> {
    if sender.is_lid() {
        client
            .get_lid_pn_entry(sender)
            .await
            .ok()
            .flatten()
            .map(|entry| {
                // `phone_number` в whatsapp-rust может быть как String, так и Jid.
                // В обоих случаях нам нужна только user-часть (цифры).
                let s = entry.phone_number.to_string();
                s.split('@').next().unwrap_or(&s).to_string()
            })
    } else if sender.server == whatsapp_rust::Server::Pn {
        Some(sender.user.to_string())
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// type checks
// ---------------------------------------------------------------------------

/// Классификация JID по типу получателя/отправителя.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JidKind {
    /// Личный номер: `...@s.whatsapp.net`
    Pn,
    /// Linked ID: `...@lid`
    Lid,
    /// Группа: `...@g.us`
    Group,
    /// Статус/броадкаст: `status@broadcast`, `...@broadcast`
    Broadcast,
    /// Канал/рассылка: `...@newsletter`
    Newsletter,
    /// Всё остальное (bot, msgr, и т.п.)
    Other,
}

impl JidKind {
    pub fn is_direct(self) -> bool {
        matches!(self, JidKind::Pn | JidKind::Lid)
    }
    pub fn is_chat(self) -> bool {
        matches!(self, JidKind::Group | JidKind::Pn | JidKind::Lid)
    }
}

impl std::fmt::Display for JidKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            JidKind::Pn => "pn",
            JidKind::Lid => "lid",
            JidKind::Group => "group",
            JidKind::Broadcast => "broadcast",
            JidKind::Newsletter => "newsletter",
            JidKind::Other => "other",
        })
    }
}

impl From<&Jid> for JidKind {
    fn from(jid: &Jid) -> Self {
        classify_jid(jid)
    }
}

/// Возвращает `true`, если строка является валидным полным JID (содержит `@` и парсится).
pub fn is_jid(raw: &str) -> bool {
    let t = raw.trim();
    t.split_once('@')
        .is_some_and(|(user, server)| !user.is_empty() && !server.is_empty())
        && t.parse::<Jid>().is_ok()
}

/// Возвращает `true`, если строка выглядит как номер телефона (только цифры после очистки).
pub fn is_phone_number(raw: &str) -> bool {
    let t = raw.trim();
    if t.is_empty() || t.contains('@') {
        return false;
    }
    let digits: usize = t.chars().filter(|c| c.is_ascii_digit()).count();
    (MIN_PHONE_DIGITS..=MAX_PHONE_DIGITS).contains(&digits)
}

/// Личный номер: `...@s.whatsapp.net`
pub fn is_pn_jid(jid: &Jid) -> bool {
    jid.server == whatsapp_rust::Server::Pn
}

/// Linked ID: `...@lid`
pub fn is_lid_jid(jid: &Jid) -> bool {
    jid.is_lid()
}

/// Группа: `...@g.us`
///
/// NB: если в `whatsapp_rust::Server` есть вариант `Group`,
/// сравнение `jid.server == Server::Group` будет дешевле и надёжнее,
/// чем `to_string().ends_with(...)` (аллокация на каждый вызов).
pub fn is_group_jid(jid: &Jid) -> bool {
    jid.to_string().ends_with("@g.us")
}

/// Статус: `status@broadcast` — отдельный сценарий, часто нужен в вебхуках.
pub fn is_status_jid(jid: &Jid) -> bool {
    jid.to_string() == "status@broadcast"
}

/// Статус/броадкаст: `status@broadcast` / `...@broadcast`.
///
/// Раньше здесь была мёртвая ветка `s == "status@broadcast" || s.ends_with("@broadcast")` —
/// первая проверка поглощается второй.
pub fn is_broadcast_jid(jid: &Jid) -> bool {
    jid.to_string().ends_with("@broadcast")
}

/// Канал/рассылка: `...@newsletter`
pub fn is_newsletter_jid(jid: &Jid) -> bool {
    jid.to_string().ends_with("@newsletter")
}

/// Определяет тип JID.
pub fn classify_jid(jid: &Jid) -> JidKind {
    if is_group_jid(jid) {
        JidKind::Group
    } else if is_lid_jid(jid) {
        JidKind::Lid
    } else if is_newsletter_jid(jid) {
        JidKind::Newsletter
    } else if is_broadcast_jid(jid) {
        JidKind::Broadcast
    } else if is_pn_jid(jid) {
        JidKind::Pn
    } else {
        JidKind::Other
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bare_phone_and_full_jids() {
        let pn = parse_target_jid("+7 (999) 123-45-67").unwrap();
        assert_eq!(pn.to_string(), "79991234567@s.whatsapp.net");

        let grp = parse_target_jid("120363000000000000@g.us").unwrap();
        assert_eq!(grp.to_string(), "120363000000000000@g.us");

        let lid = parse_target_jid("123456789@lid").unwrap();
        assert_eq!(lid.to_string(), "123456789@lid");

        assert!(parse_target_jid("").is_err());
        assert!(parse_target_jid("abc").is_err());
    }

    #[test]
    fn parses_legacy_c_us() {
        let pn = parse_target_jid("79991234567@c.us").unwrap();
        assert_eq!(pn.to_string(), "79991234567@s.whatsapp.net");
    }

    #[test]
    fn rejects_short_and_long_numbers() {
        assert!(parse_target_jid("1").is_err());
        assert!(parse_target_jid("12345").is_err());
        assert!(parse_target_jid("1234567890123456").is_err()); // 16 цифр > 15
        assert!(parse_target_jid("123456789012345").is_ok()); // 15 цифр
    }

    #[test]
    fn detects_jid_kind() {
        let pn = parse_target_jid("79991234567").unwrap();
        assert!(is_pn_jid(&pn));
        assert!(!is_group_jid(&pn));
        assert!(!is_lid_jid(&pn));
        assert_eq!(classify_jid(&pn), JidKind::Pn);
        assert_eq!(JidKind::from(&pn), JidKind::Pn);
        assert!(classify_jid(&pn).is_direct());

        let grp = parse_target_jid("120363000000000000@g.us").unwrap();
        assert!(is_group_jid(&grp));
        assert!(!is_pn_jid(&grp));
        assert_eq!(classify_jid(&grp), JidKind::Group);
        assert!(classify_jid(&grp).is_chat());

        let lid = parse_target_jid("123456789@lid").unwrap();
        assert!(is_lid_jid(&lid));
        assert!(!is_group_jid(&lid));
        assert_eq!(classify_jid(&lid), JidKind::Lid);

        let status = parse_target_jid("status@broadcast").unwrap();
        assert!(is_broadcast_jid(&status));
        assert!(is_status_jid(&status));
        assert_eq!(classify_jid(&status), JidKind::Broadcast);

        let other_bc = parse_target_jid("120363000000000000@broadcast").unwrap();
        assert!(is_broadcast_jid(&other_bc));
        assert!(!is_status_jid(&other_bc));

        let news = parse_target_jid("120363000000000000@newsletter").unwrap();
        assert!(is_newsletter_jid(&news));
        assert_eq!(classify_jid(&news), JidKind::Newsletter);
    }

    #[test]
    fn jid_kind_display() {
        assert_eq!(JidKind::Pn.to_string(), "pn");
        assert_eq!(JidKind::Group.to_string(), "group");
        assert_eq!(JidKind::Broadcast.to_string(), "broadcast");
    }

    #[test]
    fn string_level_checks() {
        assert!(is_jid("79991234567@s.whatsapp.net"));
        assert!(is_jid("120363000000000000@g.us"));
        assert!(is_jid("123456789@lid"));
        assert!(!is_jid("79991234567"));
        assert!(!is_jid(""));
        assert!(!is_jid("abc@def"));
        assert!(!is_jid("@lid")); // пустой user

        assert!(is_phone_number("+7 (999) 123-45-67"));
        assert!(is_phone_number("79991234567"));
        assert!(!is_phone_number("1"));
        assert!(!is_phone_number("120363000000000000@g.us"));
        assert!(!is_phone_number("abc"));
        assert!(!is_phone_number(""));
    }
}