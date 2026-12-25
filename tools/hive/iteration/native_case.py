def interrupt_native_publication(storage, saved, click, node, receipt, until):
    """Keep a genuine provider publication and interrupt only the task commit."""
    root = storage.parents[1]
    tasks = root / "system" / "tasks"
    held = tasks.with_name("tasks-held")
    target = storage / saved["file"]
    previous = root / "original-export"
    assert not previous.exists() and not held.exists()
    target.rename(previous)
    click("nav-board")
    click("save-as")
    moved = False
    try:
        with hold_writer(storage, None, None):
            click("save-documents")
            waiting = json.loads(node("file-task")["value"])
            assert waiting["phase"] == "waiting" and not target.exists()
            task = waiting["id"]
            journal, = (p for p in tasks.glob("*.json")
                        if json.loads(p.read_bytes())["snapshot"]["id"] == task)
            accepted = journal.read_bytes()
            assert json.loads(accepted)["snapshot"]["status"] == "Accepted"
            click("nav-activity")
            click("activity-follow-" + task[:8])
            assert node("activity-watch-selected")["name"] == "Following · " + task[:8] + " · Waiting for the library"
            click("activity-open-files")
            assert json.loads(node("file-task")["value"])["id"] == task
            tasks.rename(held)
            moved = True
        assert until(receipt) == {"status": "unknown"}
    finally:
        if moved:
            assert not tasks.exists()
            held.rename(tasks)
    assert journal.read_bytes() == accepted and target.read_bytes() == previous.read_bytes()
    proof, = (root / "sandboxes").rglob("last-save.json")
    record = json.loads(proof.read_bytes())
    assert record["result"] == saved and record["binding"]["task"] == task and record["binding"]["access"]
    return task
