import { createSignal } from "solid-js";
import { mount, storage } from "@cavetto/sdk";
import { Button, Card, Input, Label } from "@cavetto/sdk/ui";
import app from "../cavetto.json";

function Notes() {
  const saved = storage.get("note");
  const readable = saved.ok && (saved.value === null || typeof saved.value === "string");
  const [text, setText] = createSignal(saved.ok && typeof saved.value === "string" ? saved.value : "");
  const [status, setStatus] = createSignal(
    !saved.ok ? "Storage unavailable · " + saved.code :
    !readable ? "Cannot read the saved note" :
    saved.value === null ? "No saved note" : "Restored"
  );

  function edit(value: string) {
    setText(value);
    if (readable) setStatus("Unsaved changes");
  }

  function save() {
    const result = storage.set("note", text());
    setStatus(result.ok ? "Saved" : "Not saved · " + result.code);
  }

  return (
    <column id="notes" padding={20} gap={12}>
      <Card title={app.name} description="Save a short note on this device.">
        <Input id="note-input" name="Note" value={text()} placeholder="Write a note" onInput={edit} />
        <row gap={12} align="center">
          <Button id="save-note" label="Save" disabled={!readable} onClick={save} />
          <Label id="note-status">{status()}</Label>
        </row>
      </Card>
    </column>
  );
}

mount(Notes);
