//! Public snapshot and restoration adapters for each environment.

use super::{
    super::{OptimizerEnv, RetargetEnv, error::EnvError},
    EpisodeSnapshot, MaterialIdentity,
};

impl OptimizerEnv {
    /// Captures this episode without replaying its optical evaluations.
    ///
    /// # Errors
    /// Refuses unexpected changes outside angles and constraints.
    pub fn snapshot_episode(&self) -> Result<EpisodeSnapshot, EnvError> {
        EpisodeSnapshot::capture(
            &self.core,
            MaterialIdentity::new(self.source_material(), self.source_material())?,
            &self.source_features,
            &self.source_features,
        )
    }

    /// Restores a snapshot into an environment built from its original baseline and config.
    ///
    /// # Errors
    /// Refuses a different baseline, context or malformed snapshot.
    pub fn restore_episode(&mut self, snapshot: &EpisodeSnapshot) -> Result<(), EnvError> {
        let (source, _) = snapshot.checked_features(
            &self.core,
            self.source_material(),
            self.source_material(),
        )?;
        snapshot.restore(&mut self.core)?;
        self.source_features = source;
        Ok(())
    }
}

impl RetargetEnv {
    /// Captures this episode without replaying its optical evaluations.
    ///
    /// # Errors
    /// Refuses unexpected changes outside angles and constraints.
    pub fn snapshot_episode(&self) -> Result<EpisodeSnapshot, EnvError> {
        EpisodeSnapshot::capture(
            &self.core,
            MaterialIdentity::new(self.source_material(), &self.config().target_material)?,
            &self.source_features,
            &self.target_features,
        )
    }

    /// Restores a snapshot into an environment built from its original baseline and config.
    ///
    /// # Errors
    /// Refuses a different baseline, context or malformed snapshot.
    pub fn restore_episode(&mut self, snapshot: &EpisodeSnapshot) -> Result<(), EnvError> {
        let (source, target) = snapshot.checked_features(
            &self.core,
            self.source_material(),
            &self.config().target_material,
        )?;
        snapshot.restore(&mut self.core)?;
        self.source_features = source;
        self.target_features = target;
        Ok(())
    }
}
