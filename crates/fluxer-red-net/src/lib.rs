//! Talks to a Fluxer instance over HTTP and its gateway. Every call blocks, so call it off the UI thread.

mod account;
mod files;
mod gateway;
mod handoff;
mod http;
mod instance;
mod own;
mod profile;
mod room;
mod saved;
mod search;
mod secret;
mod social;
mod transfer;
mod write;

pub use account::User;
pub use files::Attachment;
pub use fluxer_red_core::{
    Block, BlockKind, Channel, Community, CoreError, CustomStatus, Directory, Embed, EmbedField,
    EmbedMedia, File, Focus, MemberRow, Members, Message, Notice, Own, Page, Person, Reaction,
    Relationship, Reply, Rules, Run, RunKind, ServerEmoji, Sticker, Volume,
};
pub use gateway::{End, News, Pace, Watch};
pub use handoff::{Handoff, HandoffStatus};
pub use http::NetError;
pub use instance::{Asset, Instance};
pub use own::Change;
pub use profile::{GuildMemberProfile, MutualGuild, Profile, ProfileDetails, ProfileUser};
pub use room::{Ask, RoomNews};
pub use saved::SavedPage;
pub use search::{SearchHit, SearchOutcome, SearchPage, SearchQuery, SearchScope};
pub use secret::Secret;
pub use social::{InviteAccepted, InviteInfo, parse_invite_code};
pub use transfer::Transfer;
pub use write::{Draft, Emoji};
