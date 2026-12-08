//! CryoxideMC (iPhone): an exporter worker in the app's Java VM instead of a JVM process of its
//! own (worker.rs on computers): `dev.cryoxide.prepare.Worker` in a class loader that lives as
//! long as this does. A CryoxideMC change to Horizon, under Horizon's licence (GNU LGPL v3 or
//! later).
use crate::*;

pub(crate) struct Worker {
    name: String,
}

impl Worker {
    pub(crate) fn new(run: &Run, name: &str, classes: &Path, cp: &str) -> Result<Self, String> {
        // The worker class (compiled with the app) first, then the exporters and the game.
        let own = run.root.join("cryoxide").join("worker");
        let classpath = format!("{}:{}:{}", own.display(), classes.display(), cp);
        jvm_ios::call(
            vec!["worker".into(), name.into(), classpath],
            Some(&run.local),
        )
        .map_err(|e| format!("The {name} exporter worker couldn't start: {e}"))?;
        Ok(Self { name: name.into() })
    }

    pub(crate) fn run(&mut self, main: &str, args: &[String], log: &Path) -> Result<(), String> {
        let mut request = vec!["task".into(), self.name.clone(), arg(log), main.into()];
        request.extend(args.iter().cloned());
        jvm_ios::call(request, None).map_err(|e| format!("Exporter {main} failed: {e}"))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = jvm_ios::call(vec!["close".into(), self.name.clone()], None);
    }
}
