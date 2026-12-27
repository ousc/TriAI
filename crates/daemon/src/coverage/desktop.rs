//! Private desktop capabilities are separate from both protocol.json and
//! replay permission. Only a successful typed operation records a read.
use super::{Caller, Entry, Permission};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Read {
    Directory,
    ManagedCall,
    SlotCall,
    Position,
}

impl Read {
    pub(super) const ALL: [Self; 4] =
        [Self::Directory, Self::ManagedCall, Self::SlotCall, Self::Position];

    pub(super) fn entry(self, observed: bool) -> Entry {
        let (page, op, variant, handler, response) = match self {
            // The host observes the matching delivery in port::Server::session.
            Self::Directory => ("repositories", "list_directory", "management",
                "port::Client::directory", "DirectoryPage"),
            Self::ManagedCall => ("honey", "call_source", "management",
                "port::Client::source", "SourceReply"),
            Self::SlotCall => ("honey", "call_source", "api-slot/1",
                "Service::call_excerpt", "Excerpt"),
            Self::Position => ("search", "position_source", "position",
                "Service::position_source", "Excerpt"),
        };
        let available = match self {
            Self::Directory | Self::ManagedCall => cfg!(target_os = "linux"),
            Self::Position | Self::SlotCall => cfg!(all(
                target_os = "linux", target_arch = "x86_64",
                feature = "native", feature = "search-text"
            )),
        };
        Entry {
            caller: Caller::Desktop(page), op, variant: Some(variant),
            permission: Permission::Read, additional_permission: None,
            handler: available.then_some(handler), response, observed,
        }
    }
}

#[cfg(target_os = "linux")]
impl<T> super::Registry<T> {
    #[cfg(feature = "repository-sync")]
    pub(crate) fn observe_window(
        &mut self,
        window: &crate::repository_sync::port::DesktopIdentity,
    ) -> Result<(), super::Error> {
        let (directory, source) = window.delivered()?;
        if directory {
            self.desktop.insert(Read::Directory);
        }
        if source {
            self.desktop.insert(Read::ManagedCall);
        }
        Ok(())
    }

    /// The inherited client enforces the negotiated capability, repository,
    /// request ID and the response shape. A successful sync is insufficient.
    pub fn dispatch_managed_read(
        &mut self,
        client: &mut crate::repository_sync::port::Client,
        caller: Caller,
        request: &super::Request,
    ) -> Result<super::Value, super::Error> {
        let (route, reply) = match (caller, request.op.as_str()) {
            (Caller::Desktop("repositories"), "list_directory") =>
                (Read::Directory, client.directory(request)?),
            (Caller::Desktop("honey"), "call_source") =>
                (Read::ManagedCall, client.source(request)?),
            _ => return Err(super::Error::Forbidden),
        };
        self.desktop.insert(route);
        Ok(reply)
    }
}

// As in position_pipe, only the trusted host passes the exact allowlist.
// These observations cover the service handlers, not a WebView or pipe test.
#[cfg(all(target_os = "linux", target_arch = "x86_64", feature = "native", feature = "search-text"))]
mod excerpts {
    use super::{Caller, Read};
    use crate::{coverage::Registry, protocol::Error, service::{Policy, Service}};
    use std::collections::BTreeSet;
    use triai_store::honey::call_source::Excerpt;

    impl<T> Registry<T> {
        pub fn dispatch_position_source(
            &mut self, service: &Service<Policy>, caller: Caller, release: &str,
            args: [&str; 2], honey_id: &str, approved: &BTreeSet<[String; 2]>,
        ) -> Result<Excerpt, Error> {
            if caller != Caller::Desktop("search") {
                return Err(Error::Forbidden);
            }
            let excerpt = service.position_source(release, args, honey_id, approved)?;
            self.desktop.insert(Read::Position);
            Ok(excerpt)
        }

        pub fn dispatch_slot_source(
            &mut self, service: &Service<Policy>, caller: Caller, release: &str,
            args: [&str; 3], honey_id: &str, approved: &BTreeSet<[String; 3]>,
        ) -> Result<Excerpt, Error> {
            if caller != Caller::Desktop("honey") {
                return Err(Error::Forbidden);
            }
            let excerpt = service.call_excerpt(release, args, honey_id, approved)?;
            self.desktop.insert(Read::SlotCall);
            Ok(excerpt)
        }
    }
}
