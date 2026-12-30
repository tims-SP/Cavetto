//! A real child publishes once. Only the provider sees completion. The manager
//! then opens two new signed VMs and delivers the missing caller result.
use super::*;
use cavetto_core::{
    exchange::{Exchange, Operation},
    tasks::{AdmittedSave, Status, TaskCursor, Tasks},
};
use cavetto_spidermonkey::{Bundle, Runtime, Target};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const PROVIDER: &str = "org.example.recipient";
const CHILD: &str = "desktop::managed::tests::continuation::save_in_owned_child";
const DATA: &[u8] = b"one publication across two processes";
const OUTPUT: &str = "one.txt";
const RECEIVER: &str = r#"
const key = "checkpoint";
const stored = () => __cavettoCapabilityCall("storage.app", "get", JSON.stringify({key})).value;
const commit = value => __cavettoCapabilityCall("storage.app", "set", JSON.stringify({key, value})).ok;
let mode = "read", observation = null;
globalThis.__cavettoReceive = message => {
  if (message.type === "prepare" || message.type === "mode") {
    globalThis.__cavettoAdmissionAvailable = onResult;
  }
  if (message.type === "prepare") return JSON.stringify(commit(message.value));
  if (message.type === "state") return JSON.stringify(stored());
  if (message.type === "observe") return JSON.stringify(observation);
  if (message.type === "mode") { mode = message.value; return "true"; }
  return "false";
};
function onResult(message) {
  const {taskId, committedCursor, count} = stored();
  if (message.type !== "task.result" || message.taskId !== taskId) return false;
  const read = () => JSON.parse(__cavettoReadAdmissionResult(JSON.stringify({
    taskId, committedCursor: mode === "wrong" ? Array(32).fill(0) : committedCursor,
  })));
  if (mode === "late") {
    Promise.resolve().then(() => { observation = read(); });
    return true;
  }
  const first = read();
  observation = {first, second: read()};
  if (mode === "commit" && first.value?.snapshot.status.Succeeded) {
    observation.committed = commit({ taskId, committedCursor: first.value.cursor, count: count + 1 });
  }
  return true;
};
"#;

struct Pair {
    runtime: Runtime,
    targets: [Target; 2],
    launches: SignedTaskPair,
    caller: Subject,
    provider: Subject,
    exchange: Exchange,
}

impl Pair {
    fn open(root: &Path) -> Self {
        let mut core = Core::open_apps(&root.join("profile")).unwrap();
        let mut runtime = Runtime::new(root.join("runtime"), Duration::from_secs(5)).unwrap();
        let mut start = |id| {
            let installed = Arc::new(core.begin_trusted_app(id).unwrap());
            let bundle =
                Bundle::from_trusted_manifest(&installed.manifest_json(), installed.source.clone())
                    .unwrap();
            let target = runtime
                .activate_signed_app(bundle, installed.clone())
                .unwrap();
            (target, installed)
        };
        let (a, app) = start(APP);
        let (b, files) = start(PROVIDER);
        let launches = SignedTaskPair::bind(&runtime, (a, &app), (b, &files)).unwrap();
        assert!(SignedTaskPair::bind(&runtime, (a, &files), (b, &app)).is_err());
        let caller = runtime.subject(a).unwrap().clone();
        let provider = runtime.subject(b).unwrap().clone();
        let mut exchange = Exchange::default();
        exchange.register(&provider, Operation::Save, 1).unwrap();
        exchange
            .grant(&caller, &provider, Operation::Save, 1)
            .unwrap();
        Self {
            runtime,
            targets: [a, b],
            launches,
            caller,
            provider,
            exchange,
        }
    }
}

fn live(exchange: &Exchange) -> impl Fn(&Subject, &Subject) -> Option<[u8; 16]> + '_ {
    |caller, provider| {
        exchange
            .has_grant(caller, provider, Operation::Save, 1)
            .then(|| exchange.save_epoch(caller, provider))
            .flatten()
    }
}

// The parent made this fixture's explicit decision for a pair of installations.
// Verify the current grant and read that same decision again at each boundary.
fn approval<'a>(
    root: &'a Path,
    exchange: &'a Exchange,
) -> impl Fn(&Subject, &Subject) -> Option<[u8; 32]> + 'a {
    move |caller, provider| {
        live(exchange)(caller, provider)?;
        let bytes = fs::read(root.join("decision")).ok()?;
        let (a, b, _): (String, String, String) = serde_json::from_slice(&bytes).ok()?;
        (a == caller.installation() && b == provider.installation())
            .then(|| Sha256::digest(bytes).into())
    }
}

#[test]
#[ignore = "run only by the manager test in a separate process"]
fn save_in_owned_child() {
    let Some(root) = std::env::var_os(FIXTURE_ROOT) else {
        return;
    };
    let root = PathBuf::from(root);
    // Use this child's actual inherited socket. A rejected attempt must
    // leave the manager ready for the first complete, live pair below.
    for retired in [0, 1] {
        let mut pair = Pair::open(&root);
        pair.runtime.close(pair.targets[retired]).unwrap();
        assert_eq!(pair.caller.is_live(), retired != 0);
        assert_eq!(pair.provider.is_live(), retired != 1);
        assert_eq!(pair.launches.report_launch().unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }
    let Pair {
        mut runtime,
        targets,
        launches,
        caller,
        provider,
        exchange,
    } = Pair::open(&root);
    launches.report_launch().unwrap();
    let verify = live(&exchange);
    let decision = approval(&root, &exchange);
    let mut tasks = Tasks::open(&root.join("tasks")).unwrap();
    let id = tasks
        .reserve_admission(&caller, &provider, &verify)
        .unwrap();
    let initial = |who| {
        tasks
            .admission_cursor(who, &id, &caller, &provider, &verify)
            .unwrap()
    };
    let cursors = [initial(&caller), initial(&provider)];
    for (target, cursor) in targets.into_iter().zip(&cursors) {
        let response = runtime
            .message(
                target,
                &json!({
                    "type":"prepare","value":{"taskId":id, "committedCursor":cursor, "count":0}
                }),
            )
            .unwrap();
        assert_eq!(response, true);
    }
    launches
        .accept(&mut tasks, &id, DATA.len(), &verify, &decision)
        .unwrap();
    assert!(launches
        .accept(&mut tasks, &id, DATA.len(), &verify, &decision)
        .is_err());
    let dir = root.join("output").canonicalize().unwrap();
    tasks
        .save_admitted_with_journal(
            &id,
            &caller,
            &provider,
            &verify,
            AdmittedSave {
                directory: &dir,
                name: OUTPUT,
                content: DATA.to_vec(),
                journal: None,
            },
        )
        .unwrap();
    let (done, _) = until(|| {
        tasks
            .read_admission_result(&provider, &id, &cursors[1], &caller, &provider, &verify)
            .unwrap()
    });
    assert!(matches!(done.status, Status::Succeeded(_)));
    assert!(launches
        .deliver(&mut runtime, targets[1], &tasks, &id, &cursors[1], &verify)
        .unwrap());
    let observed = runtime
        .message(targets[1], &json!({"type":"observe"}))
        .unwrap();
    assert_eq!(observed["first"]["value"]["snapshot"], json!(done));
    assert_eq!(observed["second"]["code"], "UNSUPPORTED_CAPABILITY");
    fs::write(
        root.join("request"),
        serde_json::to_vec(&(&id, cursors)).unwrap(),
    )
    .unwrap();
    // Signal only after the request is closed. A watchdog limits the lifetime
    // of this child should the manager disappear before terminating it.
    fs::write(root.join("ready"), []).unwrap();
    thread::park_timeout(Duration::from_secs(30));
    panic!("manager did not terminate the test child");
}

#[test]
fn two_signed_vms_recover_one_result_after_owned_process_exit() {
    exercise(RECEIVER);
    if let Some(file) = std::env::var_os("CAVETTO_TEST_ADMISSION_SDK") {
        let bundle = fs::read_to_string(file).expect("compiled external SDK application");
        exercise(&bundle);
        eprintln!("signed SDK continuation passed");
    }
}

fn exercise(source: &str) {
    let work = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&work).unwrap();
    fs::create_dir(work.join("output")).unwrap();
    let other = work.join("second-build");
    fs::create_dir(&other).unwrap();
    let digest = import_source(&work, APP, source, &["storage.app"]);
    import_source(&other, PROVIDER, source, &["storage.app"]);
    let [a, b] = {
        let mut core = Core::open_apps(&work.join("profile")).unwrap();
        core.import_app(
            &fs::read(other.join("managed.cavetto")).unwrap(),
            &fs::read(other.join("publisher.pub")).unwrap(),
        )
        .unwrap();
        [APP, PROVIDER].map(|app| {
            let installed = core.begin_trusted_app(app).unwrap();
            if installed.needs_confirmation {
                core.confirm_app(&installed).unwrap();
            }
            installed.installation.clone()
        })
    };
    let decision = work.join("decision");
    let approve = || {
        fs::write(
            &decision,
            serde_json::to_vec(&(&a, &b, uuid::Uuid::new_v4().to_string())).unwrap(),
        )
        .unwrap()
    };
    approve();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", CHILD, "--ignored", "--nocapture"])
        .env(FIXTURE_ROOT, &work);
    let mut running = ManagedApp::spawn(&mut command, APP, &digest).unwrap();
    assert_ne!(running.child.id(), std::process::id());
    let registered = until(|| {
        assert!(
            running.child.try_wait().unwrap().is_none(),
            "child exited before handoff"
        );
        work.join("ready")
            .is_file()
            .then(|| running.live_launch().unwrap())
            .flatten()
    });
    assert!(running.poll_exit().unwrap().is_none());
    running.child.kill().unwrap();
    let exit = until(|| running.poll_exit().unwrap());
    assert_eq!(
        std::os::unix::process::ExitStatusExt::signal(&exit.status),
        Some(9)
    );
    let proof = exit
        .retired
        .expect("owned process with two registered endpoints");
    assert!(proof.retired_launch(&registered));
    assert!(running.poll_exit().unwrap().unwrap().retired.is_none());

    let (id, [before, wrong]): (TaskId, [TaskCursor; 2]) =
        serde_json::from_slice(&fs::read(work.join("request")).unwrap()).unwrap();
    let journal = work.join("tasks");
    let paths = [
        work.join("output").join(OUTPUT),
        journal.join(format!("{}.json", id.as_str())),
        journal.join(format!("{}.committed", id.as_str())),
    ];
    let evidence = || {
        paths.each_ref().map(|path| {
            (
                fs::read(path).unwrap(),
                fs::metadata(path).unwrap().modified().unwrap(),
            )
        })
    };
    let original = evidence();
    assert_eq!(original[0].0, DATA);
    {
        let Pair {
            mut runtime,
            targets: [target, peer],
            launches,
            caller,
            provider,
            exchange,
        } = Pair::open(&work);
        let tasks = Tasks::open(&journal).unwrap();
        let decide = approval(&work, &exchange);
        let deliver = |rt: &mut Runtime, position: &TaskCursor| {
            launches.deliver_rebound(rt, target, &tasks, (&id, position), &proof, &decide)
        };
        let ask = |rt: &mut Runtime, kind: &str| rt.message(target, &json!({"type":kind})).unwrap();
        let mode = |rt: &mut Runtime, name: &str| {
            rt.message(target, &json!({"type":"mode","value":name}))
                .unwrap()
        };
        assert!(tasks.history(&caller).unwrap().is_empty());
        assert!(tasks.snapshot(&provider, &id).is_err());
        assert!(proof.save_predecessors(&caller, &provider).is_some());
        assert!(proof.save_predecessors(&provider, &caller).is_none());
        assert!(proof.save_predecessors(&caller, &caller).is_none());
        let single = RetiredLaunch(ManagedLaunch {
            primary: registered.primary.clone(),
            provider: None,
        });
        assert!(launches
            .deliver_rebound(
                &mut runtime,
                target,
                &tasks,
                (&id, &before),
                &single,
                &decide
            )
            .is_err());
        assert!(deliver(&mut runtime, &wrong).is_err());
        assert!(launches
            .deliver(&mut runtime, target, &tasks, &id, &before, &live(&exchange))
            .is_err());
        let initial = ask(&mut runtime, "state");
        assert_eq!(
            initial,
            json!({"taskId":id,"committedCursor":before,"count":0})
        );
        // No listener yet. Do not route to a generic handler or retire this VM.
        assert!(!deliver(&mut runtime, &before).unwrap());
        assert_eq!(ask(&mut runtime, "state"), initial);
        mode(&mut runtime, "wrong");
        deliver(&mut runtime, &before).unwrap();
        assert_eq!(ask(&mut runtime, "observe")["first"]["code"], "DENIED");
        mode(&mut runtime, "late");
        deliver(&mut runtime, &before).unwrap();
        assert_eq!(
            ask(&mut runtime, "observe")["code"],
            "UNSUPPORTED_CAPABILITY"
        );
        mode(&mut runtime, "read");
        deliver(&mut runtime, &before).unwrap();
        let read = ask(&mut runtime, "observe");
        assert_eq!(read["first"]["value"]["snapshot"]["id"], json!(id));
        let saved = &read["first"]["value"]["snapshot"]["status"]["Succeeded"];
        assert_eq!(
            *saved,
            json!({"name":OUTPUT,"bytes":DATA.len(),"sha256":cavetto_install::sha256(DATA)})
        );
        assert_eq!(read["second"]["code"], "UNSUPPORTED_CAPABILITY");
        assert_eq!(ask(&mut runtime, "state"), initial);
        mode(&mut runtime, "commit");
        deliver(&mut runtime, &before).unwrap();
        let committed = ask(&mut runtime, "observe");
        assert_eq!(committed["first"], read["first"]);
        assert_eq!(committed["committed"], true);
        let cursor: TaskCursor =
            serde_json::from_value(committed["first"]["value"]["cursor"].clone()).unwrap();
        assert_eq!(
            ask(&mut runtime, "state"),
            json!({"taskId":id,"committedCursor":cursor,"count":1})
        );
        deliver(&mut runtime, &cursor).unwrap();
        let consumed = ask(&mut runtime, "observe");
        assert_eq!(consumed["first"].get("value"), Some(&Value::Null));
        assert_eq!(consumed["second"]["code"], "UNSUPPORTED_CAPABILITY");
        assert_eq!(ask(&mut runtime, "state")["count"], 1);
        runtime.close(peer).unwrap();
        assert!(deliver(&mut runtime, &before).is_err());
    }
    {
        let mut reopened = Pair::open(&work);
        let state = reopened
            .runtime
            .message(reopened.targets[0], &json!({"type":"state"}))
            .unwrap();
        assert_eq!(state["count"], 1);
        assert_ne!(state["committedCursor"], json!(before));
        let tasks = Tasks::open(&journal).unwrap();
        let cursor = serde_json::from_value(state["committedCursor"].clone()).unwrap();
        let mut check_approval = || {
            reopened.launches.deliver_rebound(
                &mut reopened.runtime,
                reopened.targets[0],
                &tasks,
                (&id, &cursor),
                &proof,
                &approval(&work, &reopened.exchange),
            )
        };
        assert!(!check_approval().unwrap());
        fs::remove_file(&decision).unwrap();
        assert!(check_approval().is_err());
        approve();
        assert!(check_approval().is_err());
    }
    assert_eq!(evidence(), original);
    assert_eq!(fs::read_dir(work.join("output")).unwrap().count(), 1);
    fs::remove_dir_all(work).unwrap();
}
