use dendra_core::t;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use dendra_core::git;
use dendra_core::proto::{Request, Response};
use serde::{Deserialize, Serialize};

use super::http::Resp;
use super::{Server, parse};
use crate::install::{self, Action, Control, Outcome, Plan, Window};

pub const RUN_PATH: &str = "/api/setup/run";
pub const IDENTITY_PATH: &str = "/api/setup/identity";

pub const FALLBACK_AFTER: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Serialize)]
pub struct Job {
    pub tool: String,
    pub name: String,
    pub action: Action,
    pub state: JobState,
    pub message: String,
    pub error: bool,
    pub window: bool,
    #[serde(skip)]
    started: Instant,
    #[serde(skip)]
    ctl: Option<Arc<Control>>,
}

impl Job {
    pub fn view(&self) -> serde_json::Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        v["fallback"] = serde_json::Value::Bool(fallback(
            self.action,
            self.window,
            self.state,
            self.started.elapsed(),
        ));
        v
    }
}

pub fn fallback(action: Action, window: bool, state: JobState, elapsed: Duration) -> bool {
    action == Action::Login
        && !window
        && match state {
            JobState::Running => elapsed >= FALLBACK_AFTER,
            JobState::Failed => true,
            JobState::Done => false,
        }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Running,
    Done,
    Failed,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunBody {
    tool: String,
    action: Action,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdentityBody {
    #[serde(default)]
    service: Option<String>,
    name: String,
    email: String,
}

fn error(message: &str) -> Resp {
    Resp::json(
        serde_json::to_vec(&serde_json::json!({ "type": "error", "message": message }))
            .unwrap_or_default(),
    )
}

fn started(tool: &str, action: Action) -> Resp {
    Resp::json(
        serde_json::to_vec(
            &serde_json::json!({ "type": "started", "tool": tool, "action": action }),
        )
        .unwrap_or_default(),
    )
}

fn finished(action: Action, out: &Outcome) -> (JobState, String, bool) {
    match (action, out) {
        (Action::Install, Outcome::Exit(0)) => (
            JobState::Done,
            t!("설치 프로그램이 끝났습니다. 다시 확인합니다.").into(),
            false,
        ),
        (Action::Install, Outcome::Exit(code)) => (
            JobState::Failed,
            t!(
                "설치가 끝 코드 {code}로 끝났습니다. 공식 안내를 따라 직접 까십시오.",
                code = code
            ),
            true,
        ),
        (Action::Install, Outcome::Failed(why)) => (
            JobState::Failed,
            t!("설치하지 못했습니다: {why}.", why = why),
            true,
        ),
        (_, Outcome::LoggedIn) => (JobState::Done, t!("로그인됨").into(), false),
        (_, Outcome::Exit(0)) => (
            JobState::Done,
            t!("로그인 명령이 끝났습니다. 로그인했는지 다시 확인합니다.").into(),
            false,
        ),
        (_, Outcome::Exit(_)) | (_, Outcome::Stopped) => (
            JobState::Failed,
            t!("로그인을 마치지 않았습니다. 다시 누르거나 창에서 로그인하십시오.").into(),
            false,
        ),
        (_, Outcome::Failed(why)) => (
            JobState::Failed,
            t!("로그인을 끝까지 보지 못했습니다: {why}.", why = why),
            true,
        ),
    }
}

impl Server {
    pub(super) fn setup_run(&self, body: &[u8]) -> Resp {
        let b: RunBody = match parse(body) {
            Ok(b) => b,
            Err(why) => return Resp::text(400, &why),
        };
        if b.action == Action::LoginWindow {
            let mut job = self.job.lock().unwrap_or_else(|e| e.into_inner());
            if job
                .as_ref()
                .is_some_and(|j| j.state == JobState::Running && j.tool != b.tool)
            {
                return error(t!(
                    "다른 설치나 로그인이 진행 중입니다. 끝난 뒤 누르십시오."
                ));
            }
            let offered = job.as_ref().is_some_and(|j| {
                j.tool == b.tool && fallback(j.action, j.window, j.state, j.started.elapsed())
            });
            if !offered {
                return error(t!(
                    "창에서 로그인은 브라우저 로그인이 1분 넘게 끝나지 않거나 마치지 못했을 때만 합니다."
                ));
            }
            if let Some(j) = job.as_mut().filter(|j| j.state == JobState::Running) {
                let Some(ctl) = &j.ctl else {
                    return error(t!("지금은 바꿀 수 없습니다."));
                };
                ctl.to_console.store(true, Ordering::SeqCst);
                ctl.stop.store(true, Ordering::SeqCst);
                j.window = true;
                j.message = install::wait_console().into();
                return started(&b.tool, b.action);
            }
        }
        let (plan, name): (Plan, &'static str) = {
            let r = self.ready.lock().unwrap_or_else(|e| e.into_inner());
            if r.running || r.stale {
                return error(t!("다시 확인하는 중입니다. 확인이 끝난 뒤 누르십시오."));
            }
            let Some((_, _, items)) = &r.last else {
                return error(t!("준비 점검을 먼저 여십시오."));
            };
            let Some(item) = items.iter().find(|i| i.id == b.tool && i.service.is_none()) else {
                return error(t!("모르는 도구입니다."));
            };
            let plan = match b.action {
                Action::Install => item.install.clone(),
                Action::Login => item.login.clone(),
                Action::LoginWindow => item.login.as_ref().map(Plan::in_console),
            };
            let Some(plan) = plan else {
                return error(t!("지금 할 수 있는 일이 아닙니다. 다시 확인을 누르십시오."));
            };
            if let Some(why) = &plan.blocked {
                return error(why);
            }
            (plan, item.name)
        };
        let mut job = self.job.lock().unwrap_or_else(|e| e.into_inner());
        if job.as_ref().is_some_and(|j| j.state == JobState::Running) {
            return error(t!(
                "다른 설치나 로그인이 진행 중입니다. 끝난 뒤 누르십시오."
            ));
        }
        let action = match b.action {
            Action::Install => Action::Install,
            _ => Action::Login,
        };
        let ctl = Arc::new(Control::new(plan.timeout));
        let running = Job {
            tool: b.tool.clone(),
            name: name.to_string(),
            action,
            state: JobState::Running,
            message: plan.wait.into(),
            error: false,
            window: plan.window == Window::Console,
            started: Instant::now(),
            ctl: Some(Arc::clone(&ctl)),
        };
        *job = Some(running);
        drop(job);
        let (jobs, ready, launcher) = (
            Arc::clone(&self.job),
            Arc::clone(&self.ready),
            Arc::clone(&self.launcher),
        );
        let spawned = std::thread::Builder::new()
            .name("web-setup-run".into())
            .spawn(move || {
                let mut out = launcher.launch(&plan, &ctl);
                if out == Outcome::Stopped && ctl.to_console.load(Ordering::SeqCst) {
                    ctl.stop.store(false, Ordering::SeqCst);
                    out = launcher.launch(&plan.in_console(), &ctl);
                }
                if action == Action::Install && out == Outcome::Exit(0) {
                    install::refresh_path();
                }
                crate::agents::forget();
                let (state, message, error) = finished(action, &out);
                ready.lock().unwrap_or_else(|e| e.into_inner()).stale = true;
                let mut jobs = jobs.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(j) = jobs.as_mut() {
                    j.state = state;
                    j.message = message;
                    j.error = error;
                    j.ctl = None;
                }
            });
        if let Err(e) = spawned {
            let mut job = self.job.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(j) = job.as_mut() {
                j.state = JobState::Failed;
                j.message = t!("시작하지 못했습니다: {e}", e = e);
                j.error = true;
            }
        }
        started(&b.tool, b.action)
    }

    pub fn stop_setup(&self, wait: Duration) -> bool {
        {
            let job = self.job.lock().unwrap_or_else(|e| e.into_inner());
            let Some(ctl) = job
                .as_ref()
                .filter(|j| j.state == JobState::Running && j.action == Action::Login)
                .and_then(|j| j.ctl.as_ref())
            else {
                return true;
            };
            ctl.to_console.store(false, Ordering::SeqCst);
            ctl.stop.store(true, Ordering::SeqCst);
        }
        let until = Instant::now() + wait;
        loop {
            let running = self
                .job
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .is_some_and(|j| j.state == JobState::Running);
            if !running {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[cfg(test)]
    pub(crate) fn age_setup_job(&self, by: Duration) {
        if let Some(j) = self.job.lock().unwrap().as_mut() {
            j.started = j.started.checked_sub(by).unwrap();
        }
    }

    pub(super) fn setup_identity(&self, body: &[u8]) -> Resp {
        let b: IdentityBody = match parse(body) {
            Ok(b) => b,
            Err(why) => return Resp::text(400, &why),
        };
        let dir: PathBuf = match &b.service {
            None => match self.source.answer(&Request::KnowledgeShow) {
                Response::Knowledge { path: Some(p), .. } => PathBuf::from(p),
                _ => {
                    return error(t!(
                        "연결된 회사 지식 저장소가 없습니다. 처음 설정에서 적으십시오."
                    ));
                }
            },
            Some(name) => match self.source.answer(&Request::ServiceList) {
                Response::Services { services, .. } => {
                    match services.into_iter().find(|s| &s.name == name) {
                        Some(s) => PathBuf::from(s.repo),
                        None => return error(t!("그런 서비스의 코드 저장소가 없습니다.")),
                    }
                }
                _ => return error(t!("서비스 목록을 읽지 못했습니다.")),
            },
        };
        if !dir.is_dir() {
            return error(t!("저장소 폴더가 없습니다."));
        }
        let (name, email) = match git::check_identity(Some(&b.name), Some(&b.email)) {
            Ok(x) => x,
            Err(why) => return error(&why),
        };
        let known = ["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"]
            .iter()
            .all(|v| git::succeeds(&dir, &["var", v], git::TIMEOUT));
        if known {
            return error(t!(
                "이 저장소에는 이미 기록에 남길 이름이 있습니다. 바꾸지 않았습니다."
            ));
        }
        for (k, v) in [("user.name", &name), ("user.email", &email)] {
            if let Err(why) = git::text(
                &dir,
                &["config", "--local", k, v],
                &git::Opts::new(git::TIMEOUT),
            ) {
                return error(&t!("적지 못했습니다: {why}", why = why));
            }
        }
        self.ready.lock().unwrap_or_else(|e| e.into_inner()).stale = true;
        Resp::json(
            serde_json::to_vec(&serde_json::json!({ "type": "saved", "service": b.service }))
                .unwrap_or_default(),
        )
    }
}
