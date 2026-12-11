//! Where a branch already in the base is deployed, for repos deployed through a GitOps repo next to them: a sibling
//! folder named `<anything>-gitops` with `apps/<app>/overlays/<env>/kustomization.yaml`, each pinning images with
//! `newTag: <commit of this repo>`. An app is `apps/<app>/` in both repos. Read from the GitOps repo's `origin/main`
//! (its own `main` without a remote), never its working tree. No such repo: nothing, no error.
use crate::git::{self, read_opt};
use crate::{branches, par};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// A branch's deploys: per environment that runs any app it touched, (apps with it deployed, apps it touched there,
/// those without it yet, by name).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Deployed {
    #[serde(rename = "ref")]
    reference: String,
    envs: Vec<(String, u32, u32, Vec<String>)>,
}

/// env -> app -> the commits its images are pinned to.
type Pins = BTreeMap<String, BTreeMap<String, Vec<String>>>;

/// The GitOps repo next to `repo`, if any (kept per repo).
fn find(repo: &Path) -> Option<PathBuf> {
    static FOUND: LazyLock<Mutex<HashMap<PathBuf, Option<PathBuf>>>> = LazyLock::new(Mutex::default);
    if let Some(found) = FOUND.lock().unwrap().get(repo) {
        return found.clone();
    }
    let found = std::fs::read_dir(repo.parent()?).ok()?.flatten().map(|e| e.path()).find(|p| {
        p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with("-gitops")) && p.join(".git").exists() && p.join("apps").is_dir()
    });
    FOUND.lock().unwrap().insert(repo.to_path_buf(), found.clone());
    found
}

/// Brings the GitOps repo's remote up to date in the background, at most once a minute; never waited for.
fn refresh(gitops: &Path) {
    static LAST: LazyLock<Mutex<HashMap<PathBuf, Instant>>> = LazyLock::new(Mutex::default);
    let mut last = LAST.lock().unwrap();
    if last.get(gitops).is_some_and(|at| at.elapsed() < Duration::from_secs(60)) {
        return;
    }
    last.insert(gitops.to_path_buf(), Instant::now());
    let gitops = gitops.to_path_buf();
    std::thread::spawn(move || read_opt(&["fetch", "-q", "origin"], &gitops));
}

/// The pins at `rev`, in one `cat-file --batch`.
fn pins(gitops: &Path, rev: &str) -> Pins {
    let listed = read_opt(&["ls-tree", "-r", "--name-only", rev, "apps"], gitops).unwrap_or_default();
    let files: Vec<(&str, &str, &str)> = listed
        .lines()
        .filter_map(|path| {
            let mut parts = path.split('/');
            match (parts.next(), parts.next(), parts.next(), parts.next(), parts.next(), parts.next()) {
                (Some("apps"), Some(app), Some("overlays"), Some(env), Some("kustomization.yaml"), None) => Some((path, app, env)),
                _ => None,
            }
        })
        .collect();
    let input: String = files.iter().map(|(path, _, _)| format!("{rev}:{path}\n")).collect();
    let out = if files.is_empty() { String::new() } else { git::read_input(&["cat-file", "--batch"], gitops, &input).unwrap_or_default() };
    let mut pins = Pins::new();
    let mut rest = out.as_str();
    for (_, app, env) in files {
        // "<oid> blob <size>\n<content>\n" per file.
        let Some((header, body)) = rest.split_once('\n') else { break };
        let size: usize = header.rsplit(' ').next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let content = body.get(..size).unwrap_or(body);
        rest = body.get(size + 1..).unwrap_or("");
        let tags: Vec<String> = content
            .lines()
            .filter_map(|l| l.trim().strip_prefix("newTag:"))
            .map(|v| v.split('#').next().unwrap_or("").trim().trim_matches(['"', '\'']).to_string())
            .filter(|t| t.len() == 40 && t.chars().all(|c| c.is_ascii_hexdigit()))
            .collect();
        if !tags.is_empty() {
            pins.entry(env.to_string()).or_default().insert(app.to_string(), tags);
        }
    }
    pins
}

/// The commit each branch is in the base as, and the apps it touched (`apps/<x>/`): a merge, the merge commit on the
/// base's line (its first-parent diff); a fast-forward, the tip (its own diff); a squash or rebase merge, where it
/// landed (`branches::landings`), with the branch's whole diff from its fork point. Not in the base: None.
fn landing(repo: &Path, base_tip: &str, tip: &str, line: &git::MainLine, landed: &HashMap<String, String>) -> Option<(String, HashSet<String>)> {
    let names = |args: &[&str]| -> HashSet<String> {
        read_opt(args, repo)
            .unwrap_or_default()
            .lines()
            .filter_map(|p| p.strip_prefix("apps/")?.split_once('/').map(|(app, _)| app.to_string()))
            .collect()
    };
    if line.set.contains(tip) {
        return Some((tip.to_string(), names(&["diff-tree", "--no-commit-id", "--name-only", "-r", "--root", tip])));
    }
    if let Some(at) = landed.get(tip) {
        let fork = read_opt(&["merge-base", base_tip, tip], repo)?;
        return Some((at.clone(), names(&["diff", "--name-only", fork.trim(), tip])));
    }
    if git::run_output(&["merge-base", "--is-ancestor", tip, base_tip], repo).ok()?.status.success() {
        let merge = read_opt(&["rev-list", "--first-parent", "--ancestry-path", &format!("{tip}..{base_tip}")], repo)?.lines().last()?.to_string();
        let files = names(&["diff", "--name-only", &format!("{merge}^1"), &merge]);
        return Some((merge, files));
    }
    None
}

pub fn status(repo: &Path, refs: &[String], base: &str) -> Vec<Deployed> {
    let Some(gitops) = find(repo) else { return vec![] };
    refresh(&gitops);
    let rev = ["origin/main", "main"].into_iter().find_map(|r| read_opt(&["rev-parse", "--verify", "-q", r], &gitops)).map(|s| s.trim().to_string());
    let (Some(rev), Some(base_tip)) = (rev, read_opt(&["rev-parse", "--verify", "-q", base], repo).map(|s| s.trim().to_string())) else { return vec![] };
    let pins = {
        static PINS: LazyLock<Mutex<HashMap<(PathBuf, String), Pins>>> = LazyLock::new(Mutex::default);
        let key = (gitops.clone(), rev.clone());
        let cached = PINS.lock().unwrap().get(&key).cloned();
        cached.unwrap_or_else(|| {
            let read = pins(&gitops, &rev);
            PINS.lock().unwrap().insert(key, read.clone());
            read
        })
    };
    if pins.is_empty() {
        return vec![];
    }
    static CACHE: LazyLock<Mutex<HashMap<(String, String, String), Vec<(String, u32, u32, Vec<String>)>>>> = LazyLock::new(Mutex::default);
    let line = git::main_line(repo, &base_tip);
    let landed: HashMap<String, String> = branches::landings(repo, &base_tip, &[base.to_string()]).into_iter().map(|(at, tip)| (tip, at)).collect();
    let repo_key = repo.to_string_lossy().into_owned();
    par::map(refs, |reference| {
        let tip = read_opt(&["rev-parse", "--verify", "-q", &format!("{reference}^{{commit}}")], repo)?.trim().to_string();
        let key = (repo_key.clone(), tip.clone(), format!("{rev} {base_tip}"));
        if let Some(envs) = CACHE.lock().unwrap().get(&key) {
            return Some(Deployed { reference: reference.clone(), envs: envs.clone() });
        }
        let envs = match landing(repo, &base_tip, &tip, &line, &landed) {
            Some((at, apps)) => pins
                .iter()
                .filter_map(|(env, deployed)| {
                    let mut touched: Vec<(&String, &Vec<String>)> = apps.iter().filter_map(|app| deployed.get_key_value(app)).collect();
                    touched.sort();
                    let has = |tags: &Vec<String>| tags.iter().all(|t| git::run_output(&["merge-base", "--is-ancestor", &at, t], repo).is_ok_and(|o| o.status.success()));
                    let missing: Vec<String> = touched.iter().filter(|(_, tags)| !has(tags)).map(|(app, _)| app.to_string()).collect();
                    let total = touched.len() as u32;
                    (total > 0).then(|| (env.clone(), total - missing.len() as u32, total, missing))
                })
                .collect(),
            None => vec![],
        };
        CACHE.lock().unwrap().insert(key, envs.clone());
        Some(Deployed { reference: reference.clone(), envs })
    })
    .into_iter()
    .flatten()
    .filter(|d| !d.envs.is_empty())
    .collect()
}

#[cfg(test)]
mod tests {
    use crate::testutil::Repo;

    /// A fake GitOps repo next to the app's: deployed where the pin contains the branch, partly when only some of the
    /// apps it touched have it, and nothing for an environment that runs none of them.
    #[test]
    fn deploys_follow_the_pins() {
        let app = Repo::new("gitops-app");
        std::fs::create_dir_all(app.path().join("apps/api")).unwrap();
        std::fs::create_dir_all(app.path().join("apps/web")).unwrap();
        app.commit("apps/api/a.txt", "1", "init");
        let old = app.git(&["rev-parse", "HEAD"]).trim().to_string();
        app.git(&["checkout", "-q", "-b", "feat"]);
        app.commit("apps/api/a.txt", "2", "api change");
        app.commit("apps/web/w.txt", "1", "web change");
        app.git(&["checkout", "-q", "main"]);
        app.git(&["merge", "-q", "--no-ff", "-m", "Merge feat", "feat"]);
        let merged = app.git(&["rev-parse", "HEAD"]).trim().to_string();

        app.git(&["branch", "open", &old]);
        app.git(&["checkout", "-q", "open"]);
        app.commit("apps/api/o.txt", "1", "not merged");
        app.git(&["checkout", "-q", "main"]);

        // A sibling of the app's folder whose name ends in -gitops.
        let gitops = app.path().parent().unwrap().join(format!("monti-git-test-{}-gitops", std::process::id()));
        let _ = std::fs::remove_dir_all(&gitops);
        std::fs::create_dir_all(&gitops).unwrap();
        let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&gitops).args(args).status().unwrap().success());
        git(&["init", "-q", "-b", "main"]);
        let pin = |app_name: &str, env: &str, sha: &str| {
            let dir = gitops.join(format!("apps/{app_name}/overlays/{env}"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("kustomization.yaml"), format!("images:\n  - name: x\n    newTag: {sha} # bump\n")).unwrap();
        };
        pin("api", "qa", &merged);
        pin("web", "qa", &old);
        pin("api", "prod", &merged);
        pin("web", "prod", &merged);
        pin("other", "dev", &old);
        git(&["add", "."]);
        git(&["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "commit", "-q", "-m", "pins"]);

        let found = super::status(app.path(), &["feat".into(), "open".into()], "main");
        let _ = std::fs::remove_dir_all(&gitops);
        // feat: both apps in prod, only api in qa; nothing for dev (it runs neither). open: not in main, nothing.
        assert_eq!(found, [super::Deployed { reference: "feat".into(), envs: vec![("prod".into(), 2, 2, vec![]), ("qa".into(), 1, 2, vec!["web".into()])] }]);
    }
}
