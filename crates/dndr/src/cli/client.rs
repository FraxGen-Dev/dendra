use dendra_core::t;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dendra_core::ipc;
use dendra_core::paths;
use dendra_core::proto::{Request, Response};

use super::Fail;
use super::launch::Launcher;

pub trait Daemon: Send + Sync {
    fn request(&self, req: &Request) -> Result<Response, Fail>;
}

#[derive(Debug, Clone)]
pub struct Place {
    pub data_dir: PathBuf,
    pub warning: Option<String>,
}

impl Place {
    pub fn resolve(from_cli: Option<PathBuf>) -> Result<Place, Fail> {
        let dir = paths::local_alias(&paths::data_dir(from_cli)?);
        let dir = paths::canonical_data_dir(&dir).unwrap_or(dir);
        let warning = match (paths::unc_warning(&dir), paths::long_warning(&dir)) {
            (Some(a), Some(b)) => Some(format!("{a}\n{b}")),
            (a, b) => a.or(b),
        };
        Ok(Place {
            data_dir: dir,
            warning,
        })
    }

    pub fn pipe(&self) -> String {
        let dir = paths::canonical_data_dir(&self.data_dir).unwrap_or(self.data_dir.clone());
        paths::pipe_name(&dir)
    }

    pub fn dir(&self) -> &Path {
        &self.data_dir
    }
}

pub fn not_running(pipe: &str) -> String {
    t!(
        "데몬이 실행 중이 아닙니다 ({pipe}). 데몬이 필요한 명령이나 인자 없는 `dndr`이 띄웁니다\
         (`--no-start`를 주면 띄우지 않습니다). 앞에서 띄우려면 `dndr daemon run`입니다.",
        pipe = pipe
    )
}

pub struct Pipe {
    place: Place,
}

impl Pipe {
    pub fn new(place: Place) -> Self {
        Pipe { place }
    }
}

impl Daemon for Pipe {
    fn request(&self, req: &Request) -> Result<Response, Fail> {
        let pipe = self.place.pipe();
        match ipc::request(&pipe, req) {
            Ok(Response::Error { message }) => Err(Fail::Other(message)),
            Ok(r) => Ok(r),
            Err(e) if ipc::is_not_running(&e) => Err(Fail::NoDaemon(not_running(&pipe))),
            Err(e) => Err(Fail::Other(t!("데몬과 통신할 수 없습니다: {e}", e = e))),
        }
    }
}

pub struct AutoStart<'a> {
    inner: &'a dyn Daemon,
    launcher: &'a dyn Launcher,
}

impl<'a> AutoStart<'a> {
    pub fn new(inner: &'a dyn Daemon, launcher: &'a dyn Launcher) -> Self {
        AutoStart { inner, launcher }
    }
}

impl Daemon for AutoStart<'_> {
    fn request(&self, req: &Request) -> Result<Response, Fail> {
        match self.inner.request(req) {
            Err(Fail::NoDaemon(_)) => {
                self.launcher.ensure_running()?;
                self.inner.request(req)
            }
            r => r,
        }
    }
}

pub struct Revive {
    inner: Arc<dyn Daemon>,
    launcher: Arc<dyn Launcher>,
}

impl Revive {
    pub fn new(inner: Arc<dyn Daemon>, launcher: Arc<dyn Launcher>) -> Self {
        Revive { inner, launcher }
    }
}

impl Daemon for Revive {
    fn request(&self, req: &Request) -> Result<Response, Fail> {
        AutoStart::new(&*self.inner, &*self.launcher).request(req)
    }
}

pub struct AsApi<'a>(pub &'a dyn Daemon);

impl crate::ui::action::Api for AsApi<'_> {
    fn call(&self, req: &Request) -> Result<Response, String> {
        self.0.request(req).map_err(|f| f.message().to_string())
    }
}

pub struct SharedApi(pub Arc<dyn Daemon>);

impl crate::ui::action::Api for SharedApi {
    fn call(&self, req: &Request) -> Result<Response, String> {
        self.0.request(req).map_err(|f| f.message().to_string())
    }
}
