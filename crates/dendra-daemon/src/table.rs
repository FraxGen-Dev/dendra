use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use dendra_core::proto::Response;
use dendra_core::t;
use dendra_core::table::{Limits, Source, Spec, run_files};

use crate::session::Sessions;

static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn handle(
    sessions: &Sessions,
    file: &str,
    spec: &Spec,
    cwd: Option<&str>,
    node: Option<i64>,
) -> Response {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let text = read(sessions, file, spec, cwd, node);
    match text {
        Ok(text) => Response::Table { text },
        Err(message) => Response::Error { message },
    }
}

const FILES: usize = 40;

fn read(
    sessions: &Sessions,
    file: &str,
    spec: &Spec,
    cwd: Option<&str>,
    node: Option<i64>,
) -> Result<String, String> {
    if spec.more.len() >= FILES {
        return Err(t!(
            "한 번에 읽는 파일이 너무 많습니다(한도 {max}개).",
            max = FILES
        ));
    }
    let mut names = Vec::new();
    let mut one = |file: &str| -> Result<Source<BufReader<File>>, String> {
        let (f, size, name) = open(sessions, file, cwd, node)?;
        names.push(name);
        Ok(Source {
            input: BufReader::with_capacity(1 << 16, f),
            size,
        })
    };
    let first = std::iter::once(file)
        .chain(spec.more.iter().map(String::as_str))
        .map(&mut one)
        .collect::<Result<Vec<_>, _>>()?;
    let second = spec.join.as_deref().map(&mut one).transpose()?;
    let out = run_files(first, second, spec, Limits::default())?;
    Ok(format!("{} · {out}", names.join(" + ")))
}

fn open(
    sessions: &Sessions,
    file: &str,
    cwd: Option<&str>,
    node: Option<i64>,
) -> Result<(File, u64, String), String> {
    let opened = match node {
        Some(node) => crate::allow::table_scope(sessions, node)
            .and_then(|(scope, at)| {
                scope
                    .open(&crate::allow::real_text(sessions, file, &at), &at)
                    .ok()
            })
            .ok_or_else(|| {
                t!(
                    "이 대화에서 읽을 수 있는 파일이 아닙니다. 작업 폴더, 회사 지식 저장소, 이 카드 서비스의 원본 폴더 안에 \
                     있는 파일만 됩니다(.git, .env, 열쇠·로그인으로 보이는 이름은 안 됨). 회사 설정이 읽기를 묻거나 막게 \
                     해 두었으면 쓸 수 없습니다."
                )
                .to_string()
            })?,
        None => {
            let path = cwd.map_or_else(|| PathBuf::from(file), |c| Path::new(c).join(file));
            if !path.is_absolute() {
                return Err(t!("파일 경로를 확인하지 못했습니다.").into());
            }
            let f = File::open(&path).map_err(|e| {
                t!(
                    "파일을 열지 못했습니다: {path}: {e}",
                    path = path.display(),
                    e = e
                )
            })?;
            (f, path)
        }
    };
    let (f, path) = opened;
    let meta = f
        .metadata()
        .map_err(|e| t!("파일을 읽지 못했습니다: {e}", e = e))?;
    if !meta.is_file() {
        return Err(t!("파일이 아닙니다.").into());
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok((f, meta.len(), name))
}
