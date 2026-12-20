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

    pub fn account_paths(&self) -> Option<AccountPaths> {
        self.viewer
            .as_ref()
            .map(|viewer| self.engine.paths().account(viewer.pk))
    }

    pub fn front(&self) -> &Front {
        &self.call.front
    }

    pub fn by(&self) -> By {
        self.call.by
    }

    pub fn yes(&self) -> Option<&Yes> {
        self.call.yes.as_ref()
    }

    pub fn given(&self) -> bool {
        self.given
    }

    pub fn confirmed(&self) -> bool {
        self.given || self.allowed
    }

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

    pub fn reader(&mut self) -> Result<Acting, Failure> {
        let config = OpenConfig {
            spend_alone: false,
            ..self.engine.limits()
        };
        self.open(self.spec.held, config)
    }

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
