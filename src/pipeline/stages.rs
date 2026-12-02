//! Foundation stage reducer; missing evidence cannot advance the state.
use serde::{Deserialize, Serialize};

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Intake,
    Admit,
    Context,
    Normalize,
    Plan,
    AuthorizePlan,
    Execute,
    Verify,
    Publish,
}

pub const ALL: [Stage; 9] = [
    Stage::Intake,
    Stage::Admit,
    Stage::Context,
    Stage::Normalize,
    Stage::Plan,
    Stage::AuthorizePlan,
    Stage::Execute,
    Stage::Verify,
    Stage::Publish,
];

impl Stage {
    pub fn invariant(self) -> &'static str {
        match self {
            Self::Intake => "INTAKE-01",
            Self::Admit => "AUTH-01",
            Self::Context => "ACS-01",
            Self::Normalize => "FRAME-01",
            Self::Plan => "PLAN-01",
            Self::AuthorizePlan => "ADMIT-01",
            Self::Execute => "EXEC-01",
            Self::Verify => "VERIFY-01",
            Self::Publish => "CLOSE-01",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Projection {
    pub stage: Stage,
    pub completed: Vec<Stage>,
    pub active: bool,
    pub terminal: bool,
    pub state: String,
    pub error: Option<String>,
    pub goal_verified: bool,
    pub execution_started: bool,
}

impl Default for Projection {
    fn default() -> Self {
        Self {
            stage: Stage::Intake,
            completed: Vec::new(),
            active: false,
            terminal: false,
            state: "admitted".into(),
            error: None,
            goal_verified: false,
            execution_started: false,
        }
    }
}

impl Projection {
    pub fn enter(&mut self, stage: Stage) -> Result<(), String> {
        if self.terminal || self.active || ALL.get(self.completed.len()) != Some(&stage) {
            return Err(format!(
                "invalid_transition: cannot enter {stage:?} after {:?}",
                self.completed
            ));
        }
        self.stage = stage;
        self.active = true;
        self.state = "running".into();
        Ok(())
    }

    pub fn exit(&mut self, stage: Stage, passed: bool) -> Result<(), String> {
        if !self.active || self.stage != stage || !passed {
            return Err(
                "invalid_transition: stage exit requires its passing evidence check".into(),
            );
        }
        self.completed.push(stage);
        self.active = false;
        if stage == Stage::Verify {
            self.goal_verified = true;
        }
        if stage == Stage::Publish {
            self.terminal = true;
            self.state = "succeeded".into();
        }
        Ok(())
    }

    pub fn fail(&mut self, message: &str) -> Result<(), String> {
        if !self.active || self.terminal {
            return Err("invalid_transition: failure requires an active stage".into());
        }
        self.terminal = true;
        self.active = false;
        self.state = "failed".into();
        self.error = Some(message.into());
        Ok(())
    }
}
