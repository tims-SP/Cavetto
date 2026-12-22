//! Compiled application + native data bridge, without claiming Rune painting.
use super::*;

fn input(app: &mut Workspace, runtime: &mut Runtime, id: &str, kind: &str, value: Value) -> Result<(), String> {
    let scene = app.scene();
    let node = scene.find_by_public_id(id).ok_or_else(|| format!("missing control {id}"))?;
    let event: HostEvent = serde_json::from_value(json!({
        "event_id":1,"event_type":kind,"target_node_id":node,"public_id":id,
        "window_id":"books-test","scene_revision":scene.revision(),"phase":"target",
        "value":value,"pointer_capture":false,"sequence":1,"timestamp_monotonic_ns":0
    })).map_err(|error| error.to_string())?;
    app.dispatch(runtime, &[event])
}

#[test]
#[ignore = "requires current npm debug Foundation artifacts; build --foundation --profile=debug first"]
fn compiled_books_search_locates_unexcerpted_body_via_native_poll() -> Result<(), String> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for role in APPS {
        let manifest_path = root.join(format!("dist/{role}.debug.js.manifest.json"));
        let manifest = fs::read(&manifest_path).map_err(|error| format!("build current Foundation debug inputs: {error}"))?;
        let info: Value = serde_json::from_slice(&manifest).map_err(|error| error.to_string())?;
        for module in info["modules"].as_array().ok_or("module manifest missing")? {
            let path = root.join(module["module_id"].as_str().ok_or("module path missing")?);
            let data = fs::read(path).map_err(|error| error.to_string())?;
            if sha256_hex(&data) != module["digest"].as_str().ok_or("module digest missing")? {
                return Err(format!("stale debug module for {role}; rebuild from this checkout"));
            }
        }
        files.push((manifest, fs::read(root.join(format!("dist/{role}.debug.js"))).map_err(|error| error.to_string())?));
    }
    let packages = std::array::from_fn(|index| (files[index].0.as_slice(), files[index].1.as_slice()));
    let sources = || Sources::from_embedded(packages, include_bytes!("../../../apps/foundation/welcome.xml"));
    let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
    let home = temp.path().join("home");
    fs::create_dir(&home).map_err(|error| error.to_string())?;
    let mut text = (0..24).map(|index| format!("Passage {index} with unrelated body.\n")).collect::<String>();
    text.push_str("An unexcerpted hidden phrase at the end.\n");
    fs::write(home.join("long.txt"), text).map_err(|error| error.to_string())?;
    let mut runtime = Runtime::new(temp.path().join("runtime"), std::time::Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, sources()?, home.clone())?;
    app.apply(&mut runtime, SHELL, Action::Books)?;
    app.publish(&mut runtime)?;
    input(&mut app, &mut runtime, "book-import", "click", Value::Null)?;
    input(&mut app, &mut runtime, "book-text-search", "input", json!("hidden phrase"))?;
    input(&mut app, &mut runtime, "book-find-text", "click", Value::Null)?;
    assert!(app.book_scan.is_some());
    let mut polls = 0;
    while app.book_scan.is_some() {
        assert!(polls < 20, "bounded scan did not finish");
        app.poll(&mut runtime)?;
        polls += 1;
    }
    assert!(polls > 1, "search did not traverse the full book");
    input(&mut app, &mut runtime, "book-match-next", "click", Value::Null)?;
    let business = app.core.data_dir(&app.apps[&BOOKS].subject)?;
    let payload = app.media.books.payload(&home, &business);
    assert_eq!(payload["current"]["position"], 24);
    assert_eq!(payload["current"]["text"], "An unexcerpted hidden phrase at the end.");
    assert_eq!(payload["excerpts"].as_array().map(Vec::len), Some(0));
    input(&mut app, &mut runtime, "book-highlight", "click", Value::Null)?;
    assert_eq!(app.media.books.payload(&home, &business)["current"]["annotation"]["highlight"], true);
    input(&mut app, &mut runtime, "book-edit-note", "click", Value::Null)?;
    input(&mut app, &mut runtime, "book-note-draft", "input", json!("Discuss this passage 🙂"))?;
    input(&mut app, &mut runtime, "book-save-note", "click", Value::Null)?;
    assert_eq!(app.media.books.payload(&home, &business)["current"]["annotation"]["note"], "Discuss this passage 🙂");
    input(&mut app, &mut runtime, "book-find-text", "click", Value::Null)?;
    input(&mut app, &mut runtime, "book-search-cancel", "click", Value::Null)?;
    assert!(app.book_scan.is_none());
    app.close(&mut runtime);
    let mut reopened = Workspace::start(&mut runtime, sources()?, home.clone())?;
    reopened.apply(&mut runtime, SHELL, Action::Books)?;
    reopened.publish(&mut runtime)?;
    let business = reopened.core.data_dir(&reopened.apps[&BOOKS].subject)?;
    let restored = reopened.media.books.payload(&home, &business);
    assert_eq!(restored["current"]["position"], 24);
    assert_eq!(restored["current"]["annotation"], json!({"highlight":true,"note":"Discuss this passage 🙂"}));
    reopened.close(&mut runtime);
    Ok(())
}
