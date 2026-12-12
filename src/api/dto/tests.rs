use super::*;
use chrono::Utc;

#[test]
fn awapi_event_matches_golden_fixtures() {
    let msg_raw = include_str!("../../../tests/fixtures/awapi_event_message.json");
    let msg_ev: AwapiEvent = serde_json::from_str(msg_raw).unwrap();
    assert_eq!(msg_ev.event_type(), "message");
    assert_eq!(msg_ev.chat_jid(), Some("79991234567@s.whatsapp.net"));

    let roundtrip: serde_json::Value = serde_json::to_value(&msg_ev).unwrap();
    let expected: serde_json::Value = serde_json::from_str(msg_raw).unwrap();
    assert_eq!(roundtrip, expected);

    let status_raw = include_str!("../../../tests/fixtures/awapi_event_session_status.json");
    let status_ev: AwapiEvent = serde_json::from_str(status_raw).unwrap();
    assert_eq!(status_ev.event_type(), "session_status");
    let status_rt: serde_json::Value = serde_json::to_value(&status_ev).unwrap();
    let status_exp: serde_json::Value = serde_json::from_str(status_raw).unwrap();
    assert_eq!(status_rt, status_exp);
}

#[test]
fn new_media_kinds_and_rich_dtos_deserialize() {
    let ptv: MediaKind = serde_json::from_str("\"ptv\"").unwrap();
    let gif: MediaKind = serde_json::from_str("\"gif\"").unwrap();
    assert_eq!(ptv, MediaKind::Ptv);
    assert_eq!(gif, MediaKind::Gif);

    let live: SendLiveLocationRequest = serde_json::from_str(
        r#"{"to":"79991234567","latitude":55.75,"longitude":37.61,"accuracy_in_meters":15}"#,
    )
    .unwrap();
    assert_eq!(live.accuracy_in_meters, Some(15));

    let quiz: SendQuizRequest = serde_json::from_str(
        r#"{"to":"79991234567","question":"2+2?","options":["3","4"],"correct_option":1}"#,
    )
    .unwrap();
    assert_eq!(quiz.correct_option, 1);

    let preview: SendLinkPreviewRequest = serde_json::from_str(
        r#"{"to":"79991234567","text":"Check https://example.com","title":"Example"}"#,
    )
    .unwrap();
    assert_eq!(preview.title.as_deref(), Some("Example"));

    let comm: CreateCommunityRequest =
        serde_json::from_str(r#"{"name":"My Community"}"#).unwrap();
    assert!(comm.closed);
    assert!(comm.create_general_chat);
}

#[test]
fn v041_event_and_feature_dtos_roundtrip() {
    let ev_req: SendEventRequest = serde_json::from_str(
        r#"{"to":"120363012345678901@g.us","name":"Sync","start_time":1735689600,"is_scheduled_call":true,"location_latitude":55.75,"location_longitude":37.61}"#,
    )
    .unwrap();
    assert!(ev_req.is_scheduled_call);
    assert_eq!(ev_req.location_latitude, Some(55.75));

    let rsvp: RespondEventRequest = serde_json::from_str(
        r#"{"to":"120363012345678901@g.us","event_message_id":"ABC","event_creator_jid":"79991234567@s.whatsapp.net","message_secret":"00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff","response":"going","extra_guest_count":1}"#,
    )
    .unwrap();
    assert_eq!(rsvp.response, EventResponseKind::Going);
    assert_eq!(rsvp.extra_guest_count, Some(1));

    let call_link: CreateCallLinkRequest = serde_json::from_str("{}").unwrap();
    assert_eq!(call_link.media, CallLinkMediaKind::Video);

    let sent = MessageSentResponse::new("MSG1", "chat@s.whatsapp.net").with_secret("deadbeef");
    let json = serde_json::to_value(&sent).unwrap();
    assert_eq!(json["message_secret"], "deadbeef");

    let ev = AwapiEvent::EventResponse(EncEventResponseEvent {
        session_id: "s1".into(),
        chat_jid: "120363012345678901@g.us".into(),
        sender_jid: "79991234567@s.whatsapp.net".into(),
        sender_pn: None,
        event_message_id: "EVT1".into(),
        event_creator_jid: None,
        enc_payload_b64: "AAAA".into(),
        enc_iv_b64: "BBBB".into(),
        timestamp: Utc::now(),
    });
    assert_eq!(ev.event_type(), "event_response");
    assert_eq!(ev.chat_jid(), Some("120363012345678901@g.us"));
}
