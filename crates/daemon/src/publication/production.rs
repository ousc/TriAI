//! Only a detached, admitted production result enters this writer. The host
//! keeps the original ticket across the build. Never observe/rebase it here.
use super::{Error, Grant, Publisher, Result, Ticket};
use std::sync::Arc;
use triai_analysis::{
    production::{admission::Authority, release::{self, Candidate}, s01::pipeline},
    workspace::boot,
};
use triai_core::package::{EvidenceVerifier, History};
use triai_store::catalog::commit::Native;

pub enum LanguageOutcome<'a> {
    Waiting(pipeline::Stage<'a>),
    Rejected(release::Error),
    Published(String),
}

impl Publisher {
    /// The host obtained this ticket before collecting any fields. A request
    /// for additional material does not move Head or retire the old release.
    #[allow(clippy::too_many_arguments)]
    pub fn publish_language<'a, V: EvidenceVerifier + Send + Sync>(
        &self, store: &Native<V>, grant: &Grant, ticket: Ticket,
        host: &boot::Host<'_>, history: &History, request: &pipeline::Request<'a>,
        batch: release::LanguageBatch, authority: &dyn Authority,
        authorize: impl Fn(&Candidate) -> Result<()>,
    ) -> Result<LanguageOutcome<'a>> {
        if !Arc::ptr_eq(&ticket.identity, &self.identity) || !(host.authorized)() {
            return Err(Error::Denied);
        }
        let pin = &request.publication.target;
        if ticket.release != request.publication.release
            || ticket.target.generation != pin.generation
            || ticket.target.fingerprint != pin.fingerprint
        { return Err(Error::StaleTarget); }
        self.state.lock().map_err(|_| Error::ReplayMismatch)?.check(&ticket)?;
        let prepared = release::prepare_s02(host, history, request, batch, ticket.rules.clone(), authority);
        if !(host.authorized)() { return Err(Error::Denied); }
        match prepared {
            Err(error) => Ok(LanguageOutcome::Rejected(error)),
            Ok(release::Build::Waiting(stage)) => Ok(LanguageOutcome::Waiting(stage)),
            Ok(release::Build::Admitted(candidate)) => self.publish_production(
                store, grant, ticket, candidate, authorize,
            ).map(LanguageOutcome::Published),
        }
    }

    /// The live grant check also binds the current workspace and input to the
    /// candidate. It runs inside the final transaction and must not re-enter
    /// the publisher or the catalog.
    pub fn publish_production<V: EvidenceVerifier + Send + Sync>(
        &self, store: &Native<V>, grant: &Grant, ticket: Ticket, release: Candidate,
        authorize: impl Fn(&Candidate) -> Result<()>,
    ) -> Result<String> {
        if !Arc::ptr_eq(&ticket.identity, &self.identity) { return Err(Error::Denied); }
        if ticket.target != *release.target() { return Err(Error::StaleTarget); }
        if ticket.rules != release.rules() { return Err(Error::RulesChanged); }
        authorize(&release)?;
        let prepared = ticket.stage(store, grant, release.bytes())?;
        if prepared.candidate.package != *release.package() { return Err(Error::ReplayMismatch); }
        let mut state = self.state.lock().map_err(|_| Error::ReplayMismatch)?;
        state.check(&prepared.ticket)?;
        let id = store.publish_checked(grant, prepared.candidate, || authorize(&release))?;
        state.head = Some(id.clone());
        state.releases.insert(id.clone());
        state.notifications.push_back(id.clone());
        Ok(id)
    }
}
