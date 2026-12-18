//! What a use case's `run` is handed, and **the only way it reaches an
//! account**: opened under the spec's cooldown rule and the engine's limits,
//! with an agent's act recorded before the first request.

use snob_core::Pk;

use super::{Act, By, Call, Engine, Failure, Front, Sends, Spec, Viewer, WhenHeld, Yes};

use crate::session::app::{Acting, OpenConfig};
use crate::store::paths::AccountPaths;

pub struct Cx {
    engine: Engine,
    spec: Spec,
    viewer: Option<Viewer>,
    call: Call,
    given: bool,
    /// An agent's call that goes with no yes: the person allowed its action.
    allowed: bool,
    act: Act,
    act_id: Option<i64>,
    opened: bool,
}

impl Cx {
    pub(super) fn new(
        engine: Engine,
        spec: Spec,
        viewer: Option<Viewer>,
        call: Call,
        given: bool,
        act: Act,
    ) -> Self {
        Self {
            engine,
            spec,
            viewer,
            call,
            given,
            allowed: false,
            act,
            act_id: None,
            opened: false,
        }
    }

    /// The same, for an agent's call the person allowed with no yes.
    pub(super) fn allowing(mut self, allowed: bool) -> Self {
        self.allowed = allowed;
        self
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn viewer(&self) -> Option<&Viewer> {
        self.viewer.as_ref()
    }

    /// For stored reads: the files of the account the call acts as.
    pub fn account_paths(&self) -> Option<AccountPaths> {
        self.viewer
            .as_ref()
            .map(|viewer| self.engine.paths().account(viewer.pk))
    }

    pub fn front(&self) -> &Front {
        &self.call.front
    }

    /// Whether a person or an agent makes the call.
    pub fn by(&self) -> By {
        self.call.by
    }

    /// The yes the call carried, checked or not ([`Self::given`]).
    pub fn yes(&self) -> Option<&Yes> {
        self.call.yes.as_ref()
    }

    /// Whether the call carried a yes the engine checked.
    pub fn given(&self) -> bool {
        self.given
    }

    /// Whether nobody is left to ask: a yes the engine checked, or an
    /// agent's action the person allowed in what agents may do.
    pub fn confirmed(&self) -> bool {
        self.given || self.allowed
    }

    /// The account opened to send: refused in a cooldown first when the spec
    /// says so, under the engine's limits (`spend.lock`), then, for a yes an
    /// agent gave, **its act recorded before the Acting is handed back**, so
    /// before the first request and never for a call refused earlier. Once
    /// per call.
    pub fn account(&mut self) -> Result<Acting, Failure> {
        if self.spec.sends == Sends::Nothing {
            return Err(anyhow::anyhow!(
                "{} sends nothing, and opened its account to send",
                self.spec.name
            )
            .into());
        }
        let config = self.engine.limits();
        let mut app = self.open(self.spec.held, config)?;
        let confirmation = match (self.given, &self.call.yes) {
            (true, Some(Yes::Agent(yes))) => Some(crate::agents::mcp_acts::Confirmation {
                via: yes.via,
                client: yes.client.as_deref(),
                agent: yes.agent,
            }),
            // Recorded and counted in the day's cap as a yes is.
            _ if self.allowed => Some(crate::agents::mcp_acts::Confirmation {
                via: super::Via::Allowed,
                client: None,
                agent: None,
            }),
            _ => None,
        };
        if let Some(confirmation) = confirmation {
            self.act_id = crate::agents::mcp_acts::record(
                &mut app,
                Some(confirmation),
                self.act.action,
                self.act.target.as_deref(),
                Some(self.engine.writes_a_day()),
            )?;
        }
        Ok(app)
    }

    /// For a use case that sends nothing and changes what is kept here: the
    /// act an agent's yes was given for, recorded beside the acts of the
    /// calls that send, in the database of the account the yes is bound to,
    /// **before anything is changed**. Nothing for a call with no agent's yes.
    pub fn record_act(&self) -> Result<(), Failure> {
        let (true, Some(Yes::Agent(yes))) = (self.given, &self.call.yes) else {
            return Ok(());
        };
        let confirmation = crate::agents::mcp_acts::Confirmation {
            via: yes.via,
            client: yes.client.as_deref(),
            agent: yes.agent,
        };
        crate::agents::mcp_acts::record_unsent(
            &self.engine.paths().account(yes.bound_to),
            confirmation,
            self.act.action,
            self.act.target.as_deref(),
        )?;
        Ok(())
    }

    /// The account opened to read what is stored: no `spend.lock` and no
    /// act. Once per call.
    pub fn reader(&mut self) -> Result<Acting, Failure> {
        let config = OpenConfig {
            spend_alone: false,
            ..self.engine.limits()
        };
        self.open(self.spec.held, config)
    }

    /// Records on this call's act the account it turned out to be about.
    pub fn resolved(&self, app: &Acting, pk: Pk) {
        crate::agents::mcp_acts::resolved(app, self.act_id, pk);
    }

    fn open(&mut self, held: WhenHeld, config: OpenConfig) -> Result<Acting, Failure> {
        if std::mem::replace(&mut self.opened, true) {
            return Err(anyhow::anyhow!("{} opened its account twice", self.spec.name).into());
        }
        let viewer = self
            .viewer
            .clone()
            .ok_or_else(crate::foundations::sentences::no_session)?;
        self.engine
            .account_of(viewer)
            .begin_with(self.call.front.clone(), held, config)
    }
}
