use fluxer_red_mock::Mock;
use fluxer_red_net::{Instance, NetError, Relationship, Secret};

#[test]
fn relationships_can_be_requested_accepted_blocked_and_removed() {
    let mock = Mock::start();
    let token = Secret::new(mock.sign_in());
    let server = Instance::discover(mock.address()).unwrap();

    server.add_friend(&token, "@bia").unwrap();
    server
        .put_relationship(&token, "2", Relationship::FRIEND)
        .unwrap();
    server
        .put_relationship(&token, "3", Relationship::BLOCKED)
        .unwrap();
    server.remove_relationship(&token, "3").unwrap();

    let err = server.add_friend(&token, "naoexiste").unwrap_err();
    assert!(matches!(err, NetError::Api { status: 404, .. }));
}

#[test]
fn opening_a_dm_returns_its_channel_id() {
    let mock = Mock::start();
    let token = Secret::new(mock.sign_in());
    let server = Instance::discover(mock.address()).unwrap();

    assert_eq!(server.open_dm(&token, "2").unwrap(), "200");
    assert_eq!(server.open_dm(&token, "3").unwrap(), "213");
}

#[test]
fn server_invites_can_be_previewed_accepted_and_created() {
    let mock = Mock::start();
    let token = Secret::new(mock.sign_in());
    let server = Instance::discover(mock.address()).unwrap();

    let info = server
        .preview_invite(&token, "https://fluxer.com/invite/rust-br")
        .unwrap();
    assert_eq!(info.code, "rust-br");
    assert_eq!(info.guild_id, "30");
    assert_eq!(info.guild_name, "Rust Brasil");
    assert_eq!(info.member_count, Some(420));
    assert_eq!(info.online_count, Some(58));

    let joined = server.accept_invite(&token, "rust-br").unwrap();
    assert_eq!(joined.guild_id.as_deref(), Some("30"));
    assert_eq!(joined.channel_id.as_deref(), Some("301"));

    let code = server.create_invite(&token, "102").unwrap();
    assert_eq!(code, "fluxer-mock");
    assert!(server.invite_url(&code).ends_with("/invite/fluxer-mock"));

    let err = server.preview_invite(&token, "invalido").unwrap_err();
    assert!(matches!(err, NetError::Api { status: 404, .. }));
}
