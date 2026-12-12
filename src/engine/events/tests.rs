use super::*;

#[test]
fn unwraps_nested_ephemeral_and_view_once_messages() {
    let mut inner = wa::Message::default();
    inner.conversation = Some("hello".into());

    let mut fp1 = wa::message::FutureProofMessage::default();
    fp1.message = Some(inner).into();
    let mut view_once = wa::Message::default();
    view_once.view_once_message = Some(fp1).into();

    let mut fp2 = wa::message::FutureProofMessage::default();
    fp2.message = Some(view_once).into();
    let mut outer = wa::Message::default();
    outer.ephemeral_message = Some(fp2).into();

    let unwrapped = unwrap_wa_message(&outer);
    assert_eq!(unwrapped.conversation.as_deref(), Some("hello"));
}

#[test]
fn chat_jid_filtering_respects_session_settings() {
    let mut settings = SessionSettings::default();
    assert!(should_process_chat_jid(&settings, "79991234567@s.whatsapp.net", false));
    assert!(should_process_chat_jid(&settings, "120363000000@g.us", true));
    assert!(should_process_chat_jid(&settings, "status@broadcast", false));
    assert!(should_process_chat_jid(&settings, "12345@newsletter", false));

    settings.process_stories = false;
    settings.ignore_groups = true;
    settings.ignore_broadcasts = true;

    assert!(should_process_chat_jid(&settings, "79991234567@s.whatsapp.net", false));
    assert!(!should_process_chat_jid(&settings, "status@broadcast", false));
    assert!(!should_process_chat_jid(&settings, "120363000000@g.us", true));
    assert!(!should_process_chat_jid(&settings, "12345@newsletter", false));
    assert!(!should_process_chat_jid(&settings, "12345@broadcast", false));
}
