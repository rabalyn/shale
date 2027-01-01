//! Protocol major 1, a frozen snapshot (EXT-006): inside this major only additive changes are made (new optional
//! fields, methods and features), never a change of what a field means. A breaking change becomes `v2/`.

/// An enum of strings on the wire that never fails on a name it does not know: that name becomes `Other(name)`
/// (EXT-004). Serialized as the plain string.
macro_rules! open_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $var:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub enum $name {
            $($(#[$vmeta])* $var,)+
            /// A name this version of the crate does not know.
            Other(String),
        }

        impl $name {
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$var => $text,)+
                    Self::Other(s) => s,
                }
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.as_str())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let s = <String as serde::Deserialize>::deserialize(d)?;
                Ok(match s.as_str() {
                    $($text => Self::$var,)+
                    _ => Self::Other(s),
                })
            }
        }
    };
}

mod catalogue;
mod chat;
mod chat_cmd;
mod chat_session;
mod chat_timeline;
mod device_state;
mod device_state_parts;
mod diagram;
mod diagram_edit;
mod display_list;
mod display_scan;
pub mod doc;
mod engine;
mod flow;
mod forge;
mod forge_req;
mod hello;
mod importers;
mod kinds;
mod layout;
mod link_source;
mod links;
pub mod methods;
mod model;
mod net;
mod note_types;
mod panel;
mod programs;
mod schema;
mod services;
mod shapes;
mod shared_lists;
mod shared_lists_write;
mod sink;
mod sink_review;
mod sync;
mod template_build;
mod templates;
mod texts;
mod vault;
mod write;

pub use catalogue::*;
pub use chat::*;
pub use chat_cmd::*;
pub use chat_session::*;
pub use chat_timeline::*;
pub use device_state::*;
pub use device_state_parts::*;
pub use diagram::*;
pub use diagram_edit::*;
pub use display_list::*;
pub use display_scan::MAX_DISPLAY_PARTS;
pub use engine::*;
pub use flow::*;
pub use forge::*;
pub use forge_req::*;
pub use hello::*;
pub use importers::*;
pub use kinds::*;
pub use layout::*;
pub use link_source::*;
pub use links::*;
pub use model::*;
pub use net::*;
pub use note_types::*;
pub use panel::*;
pub use programs::*;
pub use schema::*;
pub use services::*;
pub use shapes::*;
pub use shared_lists::*;
pub use shared_lists_write::*;
pub use sink::*;
pub use sink_review::*;
pub use sync::*;
pub use template_build::*;
pub use templates::*;
pub use texts::*;
pub use vault::*;
pub use write::*;
