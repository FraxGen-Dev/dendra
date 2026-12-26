use crate::t;
use std::path::{Path, PathBuf};

pub const ENV_HOME: &str = "DENDRA_HOME";

pub fn data_dir(from_cli: Option<PathBuf>) -> Result<PathBuf, String> {
    let dir = match from_cli {
        Some(p) => p,
        None => match std::env::var_os(ENV_HOME) {
            Some(p) if !p.is_empty() => PathBuf::from(p),
            _ => default_dir()?,
        },
    };
    std::path::absolute(&dir).map_err(|e| {
        t!(
            "데이터 폴더 경로를 해석할 수 없습니다: {dir}: {e}",
            dir = dir.display(),
            e = e
        )
    })
}

#[cfg(windows)]
fn default_dir() -> Result<PathBuf, String> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|p| !p.is_empty())
        .map(|p| PathBuf::from(p).join("Dendra"))
        .ok_or_else(|| t!("LOCALAPPDATA 환경 변수가 없습니다. --data-dir을 주십시오.").to_string())
}

#[cfg(not(windows))]
fn default_dir() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .filter(|p| !p.is_empty())
        .map(|p| PathBuf::from(p).join(".local").join("share").join("dendra"))
        .ok_or_else(|| t!("HOME 환경 변수가 없습니다. --data-dir을 주십시오.").to_string())
}

pub fn create_data_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
    }
}

pub fn canonical_data_dir(dir: &Path) -> std::io::Result<PathBuf> {
    final_path(dir)
}

pub fn final_path(dir: &Path) -> std::io::Result<PathBuf> {
    let p = std::fs::canonicalize(dir)?;
    Ok(strip_verbatim(p))
}

pub fn inside(roots: &[PathBuf], path: &str) -> Result<PathBuf, String> {
    let outside = || t!("허용한 폴더 밖입니다").to_string();
    let at = lexical(&roots.first().ok_or_else(outside)?.join(plain(path)?));
    let p = walk(at, &|at| {
        roots
            .iter()
            .find_map(|r| Some((r.clone(), below(r, at)?)))
            .ok_or_else(outside)
    })?;
    let Some(p) = p.found() else {
        return Ok(p.path);
    };
    let real = final_path(p).map_err(|e| e.to_string())?;
    if roots.iter().any(|r| below(r, &real).is_some()) {
        Ok(real)
    } else {
        Err(outside())
    }
}

pub fn on_this_pc(path: &Path) -> Option<PathBuf> {
    let p = walk(lexical(path), &|at| {
        let root: PathBuf = at
            .components()
            .take_while(|c| !matches!(c, std::path::Component::Normal(_)))
            .collect();
        match below(&root, at) {
            Some(rest) if on_drive(at) && root.has_root() => Ok((root, rest)),
            _ => Err(String::new()),
        }
    })
    .ok()?;
    match p.found() {
        Some(f) => final_path(f).ok(),
        None => Some(p.path),
    }
}

struct Walked {
    path: PathBuf,
    exists: bool,
}

impl Walked {
    fn found(&self) -> Option<&Path> {
        self.exists.then_some(self.path.as_path())
    }
}

#[allow(clippy::type_complexity)]
fn walk(
    mut at: PathBuf,
    place: &dyn Fn(&Path) -> Result<(PathBuf, PathBuf), String>,
) -> Result<Walked, String> {
    'again: for _ in 0..32 {
        let (mut p, rest) = place(&at)?;
        let names: Vec<_> = rest
            .components()
            .map(|c| c.as_os_str().to_owned())
            .collect();
        for (i, name) in names.iter().enumerate() {
            p.push(name);
            let m = match std::fs::symlink_metadata(&p) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    p.extend(&names[i + 1..]);
                    return Ok(Walked {
                        path: p,
                        exists: false,
                    });
                }
                Err(e) => return Err(e.to_string()),
            };
            if m.is_symlink() {
                let to = std::fs::read_link(&p).map_err(|e| e.to_string())?;
                let to = strip_verbatim(to);
                plain(&to.to_string_lossy())?;
                if cfg!(windows) && to.to_string_lossy().starts_with("Volume{") {
                    return Err(t!("쓸 수 없는 경로 꼴입니다").into());
                }
                p.pop();
                at = lexical(&p.join(to));
                at.extend(&names[i + 1..]);
                continue 'again;
            }
        }
        return Ok(Walked {
            path: p,
            exists: true,
        });
    }
    Err(t!("링크가 너무 많이 이어집니다").into())
}

pub fn on_drive(p: &Path) -> bool {
    use std::path::{Component, Prefix};
    match p.components().next() {
        Some(Component::Prefix(x)) => {
            matches!(x.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        }
        _ => !cfg!(windows),
    }
}

pub fn local_folder(path: &str) -> Result<(), String> {
    let t = path.trim();
    let p = Path::new(t);
    let refused = || {
        Err(t!(
            "이 PC의 드라이브에 있는 폴더를 처음부터 다 적으십시오(예: C:\\work\\shop-app). 네트워크·장치 경로는 쓸 수 없습니다: {t}",
            t = t
        ))
    };
    if !p.is_absolute() {
        return refused();
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let disk = |p: &Path| matches!(p.components().next(), Some(Component::Prefix(x)) if matches!(x.kind(), Prefix::Disk(_)));
        if !disk(p) || !std::path::absolute(p).is_ok_and(|a| disk(&a)) {
            return refused();
        }
    }
    Ok(())
}

pub(crate) fn below(root: &Path, p: &Path) -> Option<PathBuf> {
    let mut rest = p.components();
    for r in root.components() {
        let c = rest.next()?;
        let same = if cfg!(windows) {
            c.as_os_str().to_string_lossy().to_lowercase()
                == r.as_os_str().to_string_lossy().to_lowercase()
        } else {
            c == r
        };
        if !same {
            return None;
        }
    }
    Some(rest.as_path().to_path_buf())
}

fn lexical(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

fn plain(path: &str) -> Result<&str, String> {
    let bad = || t!("쓸 수 없는 경로 꼴입니다").to_string();
    if path.contains('\0') {
        return Err(bad());
    }
    if !cfg!(windows) {
        return Ok(path);
    }
    let slash = |c: char| c == '/' || c == '\\';
    let b = path.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    let rest = if drive { &path[2..] } else { path };
    if path.starts_with(slash) && path[1..].starts_with(slash)
        || rest.contains(':')
        || drive && !rest.starts_with(slash)
        || rest.split(slash).any(odd_name)
    {
        return Err(bad());
    }
    Ok(path)
}

fn odd_name(n: &str) -> bool {
    if n == "." || n == ".." {
        return false;
    }
    if n.ends_with(['.', ' ']) {
        return true;
    }
    let stem = n.split('.').next().unwrap_or_default().trim_end();
    let u = stem.to_uppercase();
    let numbered = ["COM", "LPT"].iter().any(|h| {
        u.strip_prefix(h)
            .is_some_and(|d| d.chars().count() == 1 && "0123456789¹²³".contains(d))
    });
    numbered || ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&u.as_str())
}

pub(crate) fn strip_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        p
    }
}

pub fn local_alias(p: &Path) -> PathBuf {
    #[cfg(windows)]
    if let Some(s) = p.to_str() {
        let rest = s
            .strip_prefix(r"\\?\UNC\")
            .or_else(|| s.strip_prefix(r"\\.\UNC\"))
            .or_else(|| s.strip_prefix(r"\\").filter(|r| !r.starts_with(['?', '.'])));
        if let Some(rest) = rest {
            let mut parts = rest.splitn(3, ['\\', '/']);
            let host = parts.next().unwrap_or_default().to_lowercase();
            let share = parts.next().unwrap_or_default();
            let tail = parts.next().unwrap_or_default();
            let here = std::env::var("COMPUTERNAME")
                .map(|c| c.to_lowercase())
                .unwrap_or_default();
            let local = matches!(
                host.as_str(),
                "localhost" | "127.0.0.1" | "::1" | "[::1]" | "0:0:0:0:0:0:0:1"
            ) || (!here.is_empty() && host == here);
            let b = share.as_bytes();
            if local && b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b'$' {
                let drive = (b[0] as char).to_ascii_uppercase();
                return PathBuf::from(format!(r"{drive}:\{}", tail.replace('/', "\\")));
            }
        }
    }
    p.to_path_buf()
}

pub fn unc_warning(dir: &Path) -> Option<String> {
    let s = dir.to_string_lossy();
    (cfg!(windows) && s.starts_with(r"\\") && !s.starts_with(r"\\?\") && !s.starts_with(r"\\.\"))
        .then(|| {
            t!("데이터 폴더가 네트워크 경로(UNC)입니다: {s}. 같은 폴더를 드라이브 경로(C:\\…)로 부르는 명령과는 \
                 파이프 이름이 달라 서로 다른 데몬으로 봅니다(한 폴더에 데몬은 하나라 \"이미 실행 중\"으로 실패할 수 \
                 있습니다). 이 PC의 폴더라면 드라이브 경로로 주십시오.", s = s)
        })
}

pub const GIT_DIR_MAX: usize = 220;

pub const GIT_DIR_SPARE: usize = 4;

pub const DATA_DIR_LONG: usize = GIT_DIR_MAX - GIT_DIR_SPARE - 60;

pub fn long_warning(dir: &Path) -> Option<String> {
    let n = dir.to_string_lossy().len();
    (cfg!(windows) && n > DATA_DIR_LONG).then(|| {
        t!(
            "데이터 폴더 경로가 깁니다({n}바이트, 한글은 한 글자에 3바이트): {dir}. 코드 저장소가 이어진 카드의 작업 \
             폴더를 만들지 못할 수 있습니다(git이 긴 경로를 받지 않습니다). 더 짧은 데이터 폴더(예: C:\\Dendra)를 \
             쓰십시오. DENDRA_HOME 환경 변수나 --data-dir로 정합니다.",
            n = n,
            dir = dir.display()
        )
    })
}

#[doc(hidden)]
pub fn native(s: &str) -> String {
    if cfg!(windows) {
        s.to_string()
    } else {
        s.replace('\\', "/")
    }
}

pub fn db_path(data_dir: &Path) -> PathBuf {
    data_dir.join("dendra.db")
}

pub fn lock_path(data_dir: &Path) -> PathBuf {
    data_dir.join("dendrad.lock")
}

#[cfg(windows)]
pub fn short_path(path: &Path) -> Option<PathBuf> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut buf = vec![0u16; 1024];
    let n = unsafe { GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
    if n == 0 || n as usize >= buf.len() {
        return None;
    }
    let short = PathBuf::from(std::ffi::OsString::from_wide(&buf[..n as usize]));
    (short != path).then_some(short)
}

#[cfg(not(windows))]
pub fn short_path(_path: &Path) -> Option<PathBuf> {
    None
}

#[cfg(windows)]
pub fn pipe_name(data_dir: &Path) -> String {
    let s = data_dir.to_string_lossy();
    let s = s.trim_end_matches(['\\', '/']).to_lowercase();
    let h = fnv1a64(s.as_bytes());
    format!(r"\\.\pipe\dendra-{h:016x}")
}

pub const SOCKET_FILE: &str = "dendrad.sock";

pub const SOCKET_PATH_MAX: usize = 100;

#[cfg(unix)]
pub fn pipe_name(data_dir: &Path) -> String {
    let sock = data_dir.join(SOCKET_FILE);
    if let Some(s) = sock.to_str()
        && s.len() <= SOCKET_PATH_MAX
        && safe_socket_dir(data_dir)
    {
        return s.to_string();
    }
    use std::os::unix::ffi::OsStrExt;
    let raw = data_dir.as_os_str().as_bytes();
    let h = fnv1a64(raw.strip_suffix(b"/").unwrap_or(raw));
    let [tmp, slash_tmp] = fallback_dirs();
    let file = format!("{h:016x}.sock");
    match tmp.join(&file).to_str() {
        Some(s) if s.len() <= SOCKET_PATH_MAX => s.to_string(),
        _ => slash_tmp.join(&file).to_string_lossy().into_owned(),
    }
}

#[cfg(unix)]
pub(crate) fn fallback_dirs() -> [PathBuf; 2] {
    let uid = unsafe { libc::geteuid() };
    let name = format!("dendra-{uid}");
    let slash_tmp = Path::new("/tmp").join(&name);
    #[cfg(target_os = "linux")]
    let first = slash_tmp.clone();
    #[cfg(not(target_os = "linux"))]
    let first = std::env::temp_dir().join(&name);
    [first, slash_tmp]
}

#[cfg(unix)]
fn safe_socket_dir(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match std::fs::symlink_metadata(dir) {
        Ok(m) => {
            !m.file_type().is_symlink()
                && m.uid() == unsafe { libc::geteuid() }
                && m.mode() & 0o022 == 0
        }
        Err(_) => true,
    }
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn 이_pc의_관리_공유_unc는_드라이브_경로로_바꾸고_다른_unc는_알린다() {
        use super::{local_alias, unc_warning};
        use std::path::{Path, PathBuf};
        let to = |s: &str| local_alias(Path::new(s));
        assert_eq!(
            to(r"\\localhost\C$\Users\시험 사용자\데이터 폴더"),
            PathBuf::from(r"C:\Users\시험 사용자\데이터 폴더")
        );
        assert_eq!(
            to(r"\\127.0.0.1\d$\한글 폴더\공백 있는 곳"),
            PathBuf::from(r"D:\한글 폴더\공백 있는 곳")
        );
        assert_eq!(to(r"\\?\UNC\LOCALHOST\c$\자료"), PathBuf::from(r"C:\자료"));
        assert_eq!(to(r"\\[::1]\C$\"), PathBuf::from(r"C:\"));
        if let Ok(me) = std::env::var("COMPUTERNAME") {
            assert_eq!(
                to(&format!(r"\\{me}\C$\데이터 폴더")),
                PathBuf::from(r"C:\데이터 폴더")
            );
        }
        for same in [
            r"\\다른서버\C$\데이터",
            r"\\localhost\공유 폴더\데이터",
            r"C:\Users\시험 사용자\데이터 폴더",
            r"\\?\C:\데이터",
            r"\\.\pipe\dendra",
        ] {
            assert_eq!(to(same), PathBuf::from(same), "{same}");
        }
        assert!(
            unc_warning(Path::new(r"\\localhost\공유 폴더\데이터"))
                .is_some_and(|w| w.contains("네트워크 경로(UNC)"))
        );
        assert!(unc_warning(Path::new(r"C:\데이터 폴더")).is_none());
    }

    use super::*;

    #[test]
    fn 링크를_풀되_네트워크를_가리키면_열지_않는다() {
        let t = crate::scratch::Scratch::new("이 PC 경로");
        let top = final_path(&t).unwrap();
        let real = top.join("진짜 폴더");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("가.txt"), "x").unwrap();
        assert_eq!(
            on_this_pc(&top.join("진짜 폴더").join(".").join("가.txt")),
            Some(real.join("가.txt"))
        );
        let gone = real.join("없음").join("나.txt");
        assert_eq!(on_this_pc(&gone), Some(gone));
        let link = top.join("링크");
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd.exe")
                .args(["/d", "/c", "mklink", "/J"])
                .arg(&link)
                .arg(&real)
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(on_this_pc(&link.join("가.txt")), Some(real.join("가.txt")));
        assert_eq!(
            on_this_pc(&link.join("새 파일.txt")),
            Some(real.join("새 파일.txt"))
        );
        #[cfg(windows)]
        {
            let at = std::time::Instant::now();
            assert_eq!(on_this_pc(Path::new(r"\\192.0.2.1\공유\글.txt")), None);
            let far = top.join("먼 곳");
            if std::os::windows::fs::symlink_dir(r"\\192.0.2.1\공유", &far).is_ok() {
                assert_eq!(on_this_pc(&far.join("실린 글.txt")), None);
                assert!(inside(std::slice::from_ref(&top), r"먼 곳\실린 글.txt").is_err());
            }
            assert!(at.elapsed() < std::time::Duration::from_secs(2));
        }
    }

    #[test]
    fn 준_폴더_안의_경로만_받고_네트워크_꼴은_열지_않는다() {
        let t = crate::scratch::Scratch::new("안쪽 경로");
        let top = final_path(&t).unwrap();
        let (work, know, out) = (top.join("작업 폴더"), top.join("지식"), top.join("밖"));
        for d in [&work.join("소스"), &know, &out] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("가.txt"), "x").unwrap();
        }
        let roots = [work.clone(), know.clone()];
        let go = |p: &str| inside(&roots, p);
        assert_eq!(go("").unwrap(), work);
        assert_eq!(go("소스/가.txt").unwrap(), work.join("소스").join("가.txt"));
        assert_eq!(
            go("소스/../새 폴더/나.txt").unwrap(),
            work.join("새 폴더").join("나.txt")
        );
        assert_eq!(
            go(&know.join("가.txt").display().to_string()).unwrap(),
            know.join("가.txt")
        );
        let far = out.join("가.txt").display().to_string();
        for p in [
            "..",
            "../밖/가.txt",
            "소스/../../밖/가.txt",
            far.as_str(),
            "a\0b",
        ] {
            assert!(go(p).is_err(), "{p}");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&out, work.join("이음")).unwrap();
        #[cfg(windows)]
        {
            let o = std::process::Command::new("cmd.exe")
                .args(["/d", "/c", "mklink", "/J"])
                .arg(work.join("이음"))
                .arg(&out)
                .output()
                .unwrap();
            assert!(o.status.success());
        }
        assert!(go("이음/가.txt").is_err());
        assert!(go("이음").is_err());
        assert!(go("이음/없는 파일").is_err());
        if cfg!(windows) {
            let drive = work.display().to_string();
            let same = work.join("소스").join("가.txt");
            assert_eq!(
                go(&same.display().to_string().to_uppercase()).unwrap(),
                same
            );
            let at = std::time::Instant::now();
            for p in [
                r"\\192.0.2.1\공유\가.txt".to_string(),
                "//192.0.2.1/공유/가.txt".into(),
                r"\/192.0.2.1\공유".into(),
                r"\\?\UNC\192.0.2.1\공유\가.txt".into(),
                r"\\.\PhysicalDrive0".into(),
                r"\\.\pipe\x".into(),
                format!(r"\\?\{drive}\소스\가.txt"),
                format!(r"\??\{drive}"),
                "소스/가.txt:숨김".into(),
                "소스/가.txt::$DATA".into(),
                "C:소스".into(),
                "NUL".into(),
                "소스/com1.txt".into(),
                "LPT¹".into(),
                "conout$".into(),
                "소스/가.txt.".into(),
                "소스 /가.txt".into(),
            ] {
                assert!(go(&p).is_err(), "{p}");
            }
            assert!(at.elapsed() < std::time::Duration::from_secs(2));
        }
    }

    #[cfg(windows)]
    #[test]
    fn 파이프_이름은_대소문자와_끝_구분자를_무시한다() {
        let a = pipe_name(Path::new(r"C:\Users\alice\시험 폴더\Dendra Data"));
        let b = pipe_name(Path::new(r"c:\users\alice\시험 폴더\dendra data\"));
        assert_eq!(a, b);
        assert!(a.starts_with(r"\\.\pipe\dendra-") || !cfg!(windows));
    }

    #[test]
    fn 다른_한글_경로는_다른_파이프_이름을_얻는다() {
        let a = pipe_name(Path::new(r"C:\작업\가나"));
        let b = pipe_name(Path::new(r"C:\작업\다라"));
        assert_ne!(a, b);
    }

    #[cfg(windows)]
    #[test]
    fn 같은_폴더의_여러_표기는_같은_파이프_이름을_얻는다() {
        let tmp = crate::scratch::Scratch::new("표기");
        let root = tmp.to_path_buf();
        let long = root.join("회사 데이터 폴더");
        std::fs::create_dir_all(&long).unwrap();

        let base = pipe_name(&canonical_data_dir(&long).unwrap());
        let canon = canonical_data_dir(&long).unwrap();
        assert!(!canon.to_string_lossy().starts_with(r"\\?\"), "{canon:?}");

        let variants = [
            PathBuf::from(long.to_string_lossy().to_uppercase()),
            PathBuf::from(format!(r"{}\", long.display())),
            long.join(crate::paths::native(r"..\회사 데이터 폴더")),
            PathBuf::from(format!(r"\\?\{}", long.display())),
        ];
        for v in &variants {
            assert_eq!(
                pipe_name(&canonical_data_dir(v).unwrap()),
                base,
                "표기: {v:?}"
            );
        }

        match short_path(&long) {
            Some(short) => {
                assert_ne!(short, long);
                assert_eq!(
                    pipe_name(&canonical_data_dir(&short).unwrap()),
                    base,
                    "짧은 이름: {short:?}"
                );
            }
            None => eprintln!(
                "건너뜀: 이 볼륨은 8.3 짧은 이름을 만들지 않는다 ({})",
                long.display()
            ),
        }
    }

    #[test]
    fn 데이터_폴더는_절대_경로가_된다() {
        let d = data_dir(Some(PathBuf::from(r"상대 경로\데이터"))).unwrap();
        assert!(d.is_absolute());
        assert!(d.ends_with(r"상대 경로\데이터") || !cfg!(windows));
    }

    #[cfg(unix)]
    #[test]
    fn 소켓_경로는_데이터_폴더_안이고_길면_임시_폴더로_간다() {
        let short = Path::new("/home/사용자/시험 폴더/Dendra Data");
        assert_eq!(
            pipe_name(short),
            "/home/사용자/시험 폴더/Dendra Data/dendrad.sock"
        );
        assert_ne!(
            pipe_name(short),
            pipe_name(Path::new("/home/사용자/시험 폴더/dendra data"))
        );

        let long_a = Path::new(
            "/home/사용자/아주 긴 회사 데이터 폴더 이름/그 아래 또 긴 폴더 이름/바사아자차/가나",
        );
        let long_b = Path::new(
            "/home/사용자/아주 긴 회사 데이터 폴더 이름/그 아래 또 긴 폴더 이름/바사아자차/다라",
        );
        let (a, b) = (pipe_name(long_a), pipe_name(long_b));
        assert_ne!(a, b);
        for s in [&a, &b] {
            assert!(s.len() <= SOCKET_PATH_MAX, "{s}");
            assert!(s.ends_with(".sock"), "{s}");
            assert!(s.contains("/dendra-"), "{s}");
        }
        let with_slash = format!("{}/", long_a.display());
        assert_eq!(pipe_name(Path::new(&with_slash)), a);
    }

    #[cfg(unix)]
    #[test]
    fn 그룹이_쓸_수_있는_데이터_폴더의_소켓은_임시_폴더로_간다() {
        use std::os::unix::fs::PermissionsExt;
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = Path::new("/tmp").join(format!("dendra 시험 권한 {n}"));
        std::fs::create_dir(&dir).unwrap();
        let _g = crate::scratch::Scratch(dir.clone());
        let set =
            |m: u32| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m)).unwrap();
        set(0o775);
        let shared = pipe_name(&dir);
        assert!(!shared.starts_with(dir.to_str().unwrap()), "{shared}");
        assert!(
            fallback_dirs()
                .iter()
                .any(|f| Path::new(&shared).starts_with(f)),
            "{shared}"
        );
        set(0o757);
        assert_eq!(pipe_name(&dir), shared);
        set(0o755);
        assert_eq!(pipe_name(&dir), dir.join(SOCKET_FILE).to_str().unwrap());
        set(0o700);
        assert_eq!(pipe_name(&dir), dir.join(SOCKET_FILE).to_str().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn 데이터_폴더는_0700으로_만든다() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = crate::scratch::Scratch::new("폴더 권한");
        let root = tmp.join("뿌리");
        let dir = root.join("회사 데이터").join("노드 저장소");
        create_data_dir(&dir).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&root), 0o700);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o750)).unwrap();
        create_data_dir(&dir).unwrap();
        assert_eq!(mode(&dir), 0o750);
    }

    #[cfg(unix)]
    #[test]
    fn 같은_폴더의_여러_표기는_같은_소켓을_얻는다() {
        let tmp = crate::scratch::Scratch::new("표기");
        let root = tmp.to_path_buf();
        let long = root.join("회사 데이터 폴더");
        std::fs::create_dir_all(&long).unwrap();
        let link = root.join("바로 가기");
        std::os::unix::fs::symlink(&long, &link).unwrap();

        let base = pipe_name(&canonical_data_dir(&long).unwrap());
        let variants = [
            PathBuf::from(format!("{}/", long.display())),
            long.join("../회사 데이터 폴더"),
            link.clone(),
        ];
        for v in &variants {
            assert_eq!(
                pipe_name(&canonical_data_dir(v).unwrap()),
                base,
                "표기: {v:?}"
            );
        }
    }

    #[test]
    fn 시험은_임시_폴더_이름에_구분자를_넣지_않고_임시_폴더를_지우지_않는다() {
        fn files(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    files(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        fn inside(s: &str) -> &str {
            let mut depth = 1;
            for (i, c) in s.char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            return &s[..i];
                        }
                    }
                    _ => {}
                }
            }
            s
        }
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut all = Vec::new();
        files(crates, &mut all);
        assert!(all.len() > 20, "{}", crates.display());
        let mut bad = Vec::new();
        for f in &all {
            let text = std::fs::read_to_string(f).unwrap();
            for (at, _) in text.match_indices("temp_dir()") {
                let rest = text[at + "temp_dir()".len()..].trim_start();
                let Some(arg) = rest.strip_prefix(".join(") else {
                    continue;
                };
                let name = inside(arg);
                let quoted: Vec<&str> = name.split('"').skip(1).step_by(2).collect();
                if quoted.iter().any(|q| q.contains('\\') || q.contains('/')) {
                    bad.push(format!("{}: temp_dir().join({name})", f.display()));
                }
            }
            for (at, _) in text.match_indices("remove_dir_all(") {
                let arg = inside(&text[at + "remove_dir_all(".len()..]);
                if arg.contains("temp_dir()") {
                    bad.push(format!("{}: remove_dir_all({arg})", f.display()));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }
}

pub fn without_claude_paths(text: &str) -> String {
    let text = &outside_fences(text, "worktrees", scrub_copy);
    match std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        Ok(home) => without_claude_under(text, &home),
        Err(_) => text.to_string(),
    }
}

fn without_claude_under(text: &str, home: &str) -> String {
    let home = home.trim_end_matches(['\\', '/']).replace('\\', "/");
    if home.is_empty() || !text.contains(".claude") {
        return text.to_string();
    }
    let mut homes = vec![
        home.replace('/', "\\\\"),
        home.replace('/', "\\"),
        home.clone(),
        "~".to_string(),
    ];
    if let Some((drive, rest)) = home.split_once(":/") {
        homes.push(format!("/{}/{rest}", drive.to_ascii_lowercase()));
    }
    outside_fences(text, ".claude", |line| scrub_line(line, &homes))
}

fn outside_fences(text: &str, has: &str, f: impl Fn(&str) -> String) -> String {
    if !text.contains(has) {
        return text.to_string();
    }
    let mut fence = false;
    text.split('\n')
        .map(|line| {
            let t = line.trim_start();
            if t.starts_with("```") || t.starts_with("~~~") {
                fence = !fence;
                return line.to_string();
            }
            if !fence {
                return f(line);
            }
            let new = f(line);
            let b = t.as_bytes();
            let address = b.first() == Some(&b'/') || b.get(1) == Some(&b':');
            let said = new.trim();
            let whole = !said.contains(char::is_whitespace)
                || said == crate::t!("작업 폴더")
                || said == crate::t!("(임시 파일)");
            if address && whole {
                new
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn scrub_copy(line: &str) -> String {
    const SEP: [char; 2] = ['\\', '/'];
    const END: &str = "\"`<>|*?";
    let mut out = String::new();
    let mut done = 0;
    for (at, w) in line.match_indices("worktrees") {
        if at < done || !line[..at].ends_with(SEP) {
            continue;
        }
        let head = &line[done..at];
        let from = head.rfind(|c: char| END.contains(c)).map_or(0, |i| i + 1);
        let start = head[from..].char_indices().rfind(|&(i, c)| {
            let rest = &head[from + i..];
            let clear = !head[from..from + i].ends_with(|p: char| p.is_ascii_alphanumeric());
            let b = rest.as_bytes();
            clear
                && (c.is_ascii_alphabetic()
                    && b.get(1) == Some(&b':')
                    && matches!(b.get(2), Some(b'\\' | b'/'))
                    || c == '/'
                        && b.get(1).is_some_and(u8::is_ascii_alphabetic)
                        && b.get(2) == Some(&b'/')
                        && !head[from..from + i]
                            .ends_with(|p: char| !p.is_whitespace() && p != '('))
        });
        let Some((start, _)) = start else { continue };
        let tail = &line[at + w.len()..];
        let skip = |s: &str| s.len() - s.trim_start_matches(SEP).len();
        let a = skip(tail);
        let Some(n) = tail[a..].find(SEP) else {
            continue;
        };
        let b = a + n + skip(&tail[a + n..]);
        let card = &tail[b..];
        if a == 0 || tail[a..a + n].contains(|c| END.contains(c)) {
            continue;
        }
        let digits = card.bytes().take_while(u8::is_ascii_digit).count();
        if digits < 3 || !card[digits..].starts_with('-') {
            continue;
        }
        let len = card
            .find(|c: char| {
                SEP.contains(&c) || c.is_whitespace() || END.contains(c) || ",)]'".contains(c)
            })
            .unwrap_or(card.len());
        let len = card[..len].trim_end_matches(['.', ':']).len();
        let sep = skip(&card[len..]);
        out.push_str(&line[done..done + from + start]);
        let inside = card[len + sep..]
            .chars()
            .next()
            .is_some_and(|c| !c.is_whitespace() && !END.contains(c) && !",)]'".contains(c));
        if sep == 0 || !inside {
            out.push_str(crate::t!("작업 폴더"));
        }
        done = at + w.len() + b + len + sep;
    }
    out.push_str(&line[done..]);
    out
}

fn scrub_line(line: &str, homes: &[String]) -> String {
    let mut out = String::new();
    let mut done = 0;
    for (at, _) in line.match_indices(".claude") {
        if at < done {
            continue;
        }
        let head = &line.as_bytes()[done..at];
        let Some(start) = homes.iter().find_map(|h| {
            let n = h.len();
            let sep = if head.ends_with(b"\\\\") {
                2
            } else if head.ends_with(b"\\") || head.ends_with(b"/") {
                1
            } else {
                return None;
            };
            let from = head.len().checked_sub(n + sep)?;
            head[from..from + n]
                .eq_ignore_ascii_case(h.as_bytes())
                .then_some(done + from)
        }) else {
            continue;
        };
        let after = at + ".claude".len();
        let tail = &line[after..];
        if !tail.starts_with(['\\', '/']) {
            continue;
        }
        let len = tail
            .find(|c: char| !c.is_ascii_graphic() || "\"'`()[]<>|,*".contains(c))
            .unwrap_or(tail.len());
        let path = tail[..len].trim_end_matches(['.', ':', '\\', '/']);
        out.push_str(&line[done..start]);
        if path.contains("tool-results") {
            out.push_str(crate::t!("(임시 파일)"));
        } else {
            out.push_str(path.rsplit(['\\', '/']).next().unwrap_or(path));
        }
        done = after + path.len();
    }
    out.push_str(&line[done..]);
    out
}

#[cfg(test)]
mod claude_path_tests {
    use super::without_claude_under;

    #[test]
    fn 작업_사본의_주소는_안의_자리만_남는다() {
        let got = super::without_claude_paths;
        let d = r"C:\Users\kim\AppData\Local\dendra\worktrees\주문 앱\025-첫-화면";
        for (a, b) in [
            (
                format!(r"저장: {d}\drafts\안내.html."),
                r"저장: drafts\안내.html.",
            ),
            (format!("`{d}`에서 돌렸다"), "`작업 폴더`에서 돌렸다"),
            (format!("({d}) 확인"), "(작업 폴더) 확인"),
            (format!(r"{d}\a.md, {d}\b.md"), "a.md, b.md"),
            (
                "file: /c/Users/kim/d/worktrees/app/025-x/src/a.rs:12".into(),
                "file: src/a.rs:12",
            ),
            (
                r"C:\\Users\\kim\\d\\worktrees\\app\\025-x\\a.rs".into(),
                "a.rs",
            ),
        ] {
            let b = b.replace("작업 폴더", crate::t!("작업 폴더"));
            assert_eq!(got(&a), b, "{a}");
        }
        assert_eq!(
            got("```\nC:\\d\\worktrees\\app\\025-x\\src\\a.rs\n```"),
            "```\nsrc\\a.rs\n```"
        );
        for t in [
            r"C:\work\worktrees\app\main\a.rs",
            "worktrees 폴더",
            "```\ncd C:\\d\\worktrees\\app\\025-x\n```",
            "```\nC:\\d\\worktrees\\app\\025-x\\a.exe --out b\n```",
            "https://example.com/a/worktrees/app/025-x/a",
        ] {
            assert_eq!(got(t), t);
        }
    }

    #[test]
    fn 사용자_폴더의_claude_주소만_뺀다() {
        let home = r"C:\Users\kim";
        let got = |t: &str| without_claude_under(t, home);
        let blob =
            r"C:\Users\kim\.claude\projects\C--work\ab-1\tool-results\mcp-dendra-blob-1-x.png";
        let out = got(&format!("Screenshots: Desktop: {blob}, 확인"));
        assert!(!out.contains("kim") && !out.contains("blob"), "{out}");
        assert!(
            out.starts_with("Screenshots: Desktop: (") && out.ends_with(", 확인"),
            "{out}"
        );
        let out = got(&format!("`{blob}`에 저장"));
        assert!(!out.contains("kim") && out.ends_with("`에 저장"), "{out}");
        for p in [
            "c:/users/kim/.claude/plans/plan.md",
            "/c/Users/kim/.claude/plans/plan.md",
            "~/.claude/plans/plan.md",
            r"C:\\Users\\kim\\.claude\\plans\\plan.md",
        ] {
            assert_eq!(got(&format!("자리: {p}.")), "자리: plan.md.", "{p}");
        }
        assert_eq!(
            got("```\nC:\\Users\\kim\\.claude\\a.png\n```"),
            "```\na.png\n```"
        );
        for t in [
            r"C:\work\.claude\settings.json",
            r"C:\Users\lee\.claude\a.png",
            r"C:\Users\kim\work\a.png",
            "```\ncopy C:\\Users\\kim\\.claude\\a.png b\n```",
            "`.claude` 폴더",
        ] {
            assert_eq!(got(t), t);
        }
    }
}
