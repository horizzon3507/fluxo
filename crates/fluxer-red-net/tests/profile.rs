use fluxer_red_mock::Mock;
use fluxer_red_net::{Instance, NetError, Secret};

#[test]
fn profile_fetches_user_details_and_community_membership() {
    let mock = Mock::start();
    let token = Secret::new(mock.sign_in());
    let server = Instance::discover(mock.address()).unwrap();

    let plain = server.profile(&token, "2", None).unwrap();
    assert_eq!(plain.user.username, "bia");
    assert_eq!(plain.display_name(), "Bia");
    assert_eq!(plain.bio(), "Design, café e tipografia.");
    assert_eq!(plain.pronouns(), "ela/dela");
    assert_eq!(plain.accent_color(), Some(0x61AFEF));
    assert!(plain.guild_member.is_none());

    let in_guild = server.profile(&token, "2", Some("10")).unwrap();
    assert_eq!(in_guild.display_name(), "Bia (Design)");
    assert_eq!(in_guild.bio(), "Design na comunidade Fluxer.");
    assert_eq!(in_guild.accent_color(), Some(0xE06C75));
    assert_eq!(in_guild.guild_avatar(), Some("guild-bia"));
    assert_eq!(in_guild.joined_at(), Some("2025-03-14T12:00:00Z"));
    assert_eq!(in_guild.mutual_guilds.len(), 1);
}

#[test]
fn unknown_profile_is_refused() {
    let mock = Mock::start();
    let token = Secret::new(mock.sign_in());
    let server = Instance::discover(mock.address()).unwrap();

    let err = server.profile(&token, "999", None).unwrap_err();
    assert!(matches!(err, NetError::Api { status: 404, .. }));
}
