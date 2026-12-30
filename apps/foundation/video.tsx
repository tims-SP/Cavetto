// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createEffect, createMemo, createSignal, flush, mapArray, Show } from "solid-js";
import { start, Heading, Action, theme } from "./app.tsx";
import { Button, Input } from "../../packages/ui-kit/solid/index.js";
import { WorkList } from "./work-list.tsx";
import { MediaFeedback, MediaImport, RemoveItem } from "./media-workspace.tsx";
import { createCursor, createImportCursor, createRemoval } from "./media-selection.ts";
import { mediaTitles } from "./media-titles.ts";

interface VideoItem {
  id: string;
  name: string;
  title: string;
}

interface VideoState {
  playlist: VideoItem[];
  available?: string[];
  recentImport?: string;
  current?: string | null;
  position: number;
  playing: boolean;
  opening?: boolean;
  pausing?: boolean;
  seeking?: boolean;
  playback?: "local" | "browser" | "unsupported";
  surface?: boolean;
  unavailable_reason?: string;
  subtitle_capable?: boolean;
  subtitle_invalid?: boolean;
  audio_missing?: boolean;
  caption?: string | null;
  subtitle_files?: string[];
  subtitle_loaded?: boolean;
  subtitle_visibility?: boolean;
  subtitle_hidden?: boolean;
  status?: string;
  receipt?: Record<string, unknown> | null;
}

function parseSeekTime(value: string): number | undefined {
  if (!/^\d+(?::[0-5]\d){0,2}(?:\.\d+)?$/.test(value)) return;
  const [whole, fraction] = value.split(".");
  if (whole === undefined) return;
  let position = 0;
  for (const part of whole.split(":")) {
    position = position * 60 + Number(part);
    if (!Number.isFinite(position) || position > 86400) return;
  }
  if (fraction !== undefined) {
    if (position === 86400 && /[1-9]/.test(fraction)) return;
    position += Number("0." + fraction);
  }
  return position;
}

start<VideoState>({ playlist: [], available: [], current: null, position: 0, playing: false }, (state, send, hasPending) => {
  const files = createImportCursor(() => state().available, () => state().playlist, () => state().recentImport);
  // An empty projection retires any pinned row, even if the same ID returns.
  const hasPlaylist = createMemo(() => state().playlist.length > 0);
  const playlist = createMemo(() => hasPlaylist()
    ? createCursor(() => state().playlist, video => video.id, () => state().current)
    : undefined);
  const titles = createMemo(() => mediaTitles(state().playlist));
  const candidate = () => playlist()?.item();
  const current = () => state().playlist.find(video => video.id === state().current);
  // Bind Select to both IDs, independent of object replacement on position ticks.
  const currentId = createMemo(() => state().current);
  const candidateId = createMemo(() => candidate()?.id);
  const selectTarget = createMemo(() => {
    const id = candidateId();
    return id && id !== currentId() ? { id } : undefined;
  });
  // Flush a queued storage denial or switch before sending a click.
  const request: typeof send = (action, data) => {
    const active = currentId();
    flush();
    if (currentId() === active && hasPlaylist()) send(action, data);
  };
  const removal = createRemoval(candidate, id => request("video_remove", { id }), files.item, currentId);
  const canPlay = () => state().playback === "local" || state().playback === "browser";
  const hasTrack = createMemo(() => state().subtitle_loaded === true && !state().subtitle_invalid);
  // Keep each candidate and local display preference for this session only.
  // Removing an entry must also dispose its choices.
  const choices = mapArray(
    () => canPlay() && state().subtitle_capable === true ? state().playlist.map(video => video.id) : [],
    id => {
      const [path, choose] = createSignal<string>();
      const [hidden, setHidden] = createSignal<boolean>(previous =>
        currentId() === id && !hasTrack() ? false : previous ?? false);
      return { id, path, choose, hidden, setHidden };
    },
  );
  const subtitleTarget = createMemo(() => choices().find(choice => choice.id === currentId()));
  // Web draws its own caption overlay. Only offer a switch when the host
  // reports its setting, and wait for that setting to change after a request.
  const hidden = createMemo(() => {
    const local = subtitleTarget()?.hidden();
    if (!hasTrack()) return;
    if (state().playback === "local" && state().subtitle_visibility === true) return local;
    if (state().playback === "browser" && typeof state().subtitle_hidden === "boolean") return state().subtitle_hidden;
  });
  const visibilityTarget = createMemo(() => {
    const target = subtitleTarget(), value = hidden();
    return target && typeof value === "boolean" ? { target, hidden: value } : undefined;
  });
  const transition = () => state().seeking ? "Seeking…"
    : state().pausing ? "Pausing…" : state().opening ? "Opening…" : "";
  // Home scans are bounded. A missing listing is a hint, never a reason
  // to disable Play or discard the checkpoint for this path.
  const unlisted = () => {
    const video = current();
    const { available, playing, playback, surface } = state();
    return !!video && canPlay() && !playing && !transition() && !(playback === "local" && surface)
      && available?.includes(video.name) === false;
  };
  // A ten-second step can carry the rounding error of the larger value
  // across a half-tenth boundary. Correct only the label, never the seek.
  const clock = () => {
    const position = state().position;
    const tolerance = Number.EPSILON * (position + 10);
    return (Math.round((position + tolerance) * 10) / 10).toFixed(1);
  };
  const playbackStatus = () => canPlay()
    ? transition() || (state().playing ? "Playing" : "Paused")
    : state().unavailable_reason || "Playback unavailable on this host";
  // Follow the new file only after the host commits it.
  let importing: string | undefined;
  createEffect(() => [current(), playlist(), state().receipt] as const, ([row, list, receipt]) => {
    if (importing && !receipt && row?.name === importing) list?.follow();
    importing = undefined;
  });
  function importVideo() {
    const path = files.item();
    flush();
    if (!path || files.item() !== path) return;
    removal().cancel();
    importing = path;
    send("video_import", { path });
  }
  function move(step: -1 | 1) {
    removal().cancel();
    playlist()?.move(step);
  }
  function togglePlayback(id: string, play: boolean) {
    flush();
    if (id !== currentId() || !canPlay() || transition() || state().playing === play) return;
    request(play ? "video_play" : "video_pause");
  }
  function seek(id: string, delta: -10 | 10) {
    flush();
    if (id !== currentId() || transition()) return;
    const position = Math.max(0, Math.min(86400, state().position + delta));
    if (position !== state().position) request("video_seek", { position });
  }
  const seekId = createMemo(() => canPlay() ? current()?.id : undefined);
  const seekTarget = createMemo(() => {
    const id = seekId();
    return id ? { id } : undefined;
  });
  function SeekControls(props: { target: { id: string } }) {
    const [draft, setDraft] = createSignal("");
    const [invalidAttempt, setInvalidAttempt] = createSignal<symbol>();
    const invalid = () => invalidAttempt() !== undefined;
    function ready() {
      flush();
      return seekTarget() === props.target && currentId() === props.target.id && canPlay() && !transition()
        && !["video_seek", "video_select", "video_next", "video_previous", "video_import",
          "video_remove", "video_play", "video_pause", "video_subtitle_file", "video_subtitle_clear"].some(hasPending);
    }
    function edit(value: string) {
      if (!ready()) return;
      setDraft(value);
      setInvalidAttempt(undefined);
    }
    function submit(value: string) {
      if (!ready() || value !== draft()) return;
      const position = parseSeekTime(draft().trim());
      setInvalidAttempt(position === undefined ? Symbol() : undefined);
      if (position !== undefined) send("video_seek", { position });
    }
    const go = createMemo(() => {
      const text = draft();
      return () => submit(text);
    });
    // Only offer a value that the time field can read back without rounding.
    const currentTime = createMemo(() => {
      if (!invalid()) return;
      const position = state().position;
      if (!Number.isFinite(position)) return;
      const value = String(position);
      if (parseSeekTime(value) === position) return value;
    });
    function useCurrentTime(attempt: symbol) {
      if (!ready() || invalidAttempt() !== attempt) return;
      const value = currentTime();
      if (value === undefined) return;
      setDraft(value);
      setInvalidAttempt(undefined);
    }
    function goToStart() {
      if (!ready()) return;
      setInvalidAttempt(undefined);
      send("video_seek", { position: 0 });
    }
    return (
      <row id="video-seek-controls" gap={6} minWidth={0} align="center" flexWrap={true}>
        <Input id="video-seek-time" name="Seek time" theme={theme().name} placeholder="1:30:00" value={draft()}
          disabled={!!transition()} invalid={invalid()} onInput={edit} onChange={submit} />
        <Action id="video-seek-submit" compact disabled={!!transition()} onClick={go()}>Go to time</Action>
        <Action id="video-seek-start" compact disabled={!!transition()} onClick={goToStart}>Go to start</Action>
        <Show when={currentTime() !== undefined && invalidAttempt()} keyed>{attempt => (
          <Button id="video-seek-current" size="sm" variant="outline" theme={theme().name}
            name="Use current time" label="Use current time" disabled={!!transition()}
            onClick={() => useCurrentTime(attempt)} />
        )}</Show>
        <label id="video-seek-help" width="full" role="status" color={invalid() ? theme().warn : theme().muted} fontSize={13}>
          {(invalid() ? "Invalid time. " : "") + "Use seconds, m:ss or h:mm:ss with optional decimal seconds (0–86400s)."}
        </label>
      </row>
    );
  }
  function PlaylistStep(props: { step: -1 | 1 }) {
    // A refresh can reorder the neighbors without changing the playing item.
    const target = createMemo(() => {
      const { playlist, current } = state();
      if (playlist.length < 2) return;
      const index = playlist.findIndex(entry => entry.id === current);
      if (index < 0) return;
      const neighbor = playlist[(index + props.step + playlist.length) % playlist.length];
      return neighbor && JSON.stringify([current, neighbor.id]);
    });
    function change(key: string) {
      flush();
      if (key !== target()) return;
      removal().cancel();
      playlist()?.pin();
      request(props.step === 1 ? "video_next" : "video_previous");
    }
    return (
      <Show when={target()} keyed>
        {key => <Action id={props.step === 1 ? "video-playlist-next" : "video-playlist-previous"}
          onClick={() => change(key)}>{props.step === 1 ? "Next video" : "Previous video"}</Action>}
      </Show>
    );
  }
  function choose(entry: VideoItem, index: number) {
    flush();
    if (state().playlist[index]?.id !== entry.id) return;
    removal().cancel();
    playlist()?.pin(entry);
  }
  return (
    <column id="video" gap={10} width="full" minWidth={0} flexShrink={0}>
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <Heading>Video player</Heading>
        <label id="video-count" color={theme().muted} fontSize={14}>{"Playlist · " + state().playlist.length}</label>
      </row>
      <row id="video-desk" gap={18} minWidth={0} align="start" flexWrap={true}>
        <Show when={current()}>
          <column width={392} flexGrow={4} flexShrink={1} minWidth={236} gap={10}>
            {/* The painted input check requires transport and details to be consecutive siblings. */}
            <row id="video-transport" flexWrap={true} align="center" gap={8}>
              <Show when={canPlay() && transition()}>
                <label width={78} color={theme().muted}>{transition()}</label>
              </Show>
              <Show when={currentId()} keyed>
                {id => (
                  <>
                    <Show when={canPlay() && !transition() && !state().playing}>
                      <Action id="video-play" primary onClick={() => togglePlayback(id, true)}>Play</Action>
                    </Show>
                    <Show when={canPlay() && !transition() && state().playing}>
                      <Action id="video-pause" primary onClick={() => togglePlayback(id, false)}>Pause</Action>
                    </Show>
                    <Show when={state().position > 0}>
                      <Action id="video-back" disabled={!!transition()} onClick={() => seek(id, -10)}>Back 10s</Action>
                    </Show>
                    <Show when={state().position < 86400}>
                      <Action id="video-forward" disabled={!!transition()} onClick={() => seek(id, 10)}>Forward 10s</Action>
                    </Show>
                  </>
                )}
              </Show>
              <PlaylistStep step={-1} />
              <PlaylistStep step={1} />
            </row>
            {/* Keep the clock beside multiline cues when space permits. Both
                remain direct children for the host’s painted input check. */}
            <row id="video-details" gap={8} minWidth={0} align="start" flexWrap={true}>
              <Show when={canPlay() && state().surface}>
                <media_surface id="video-output" surfaceId="video-output" width="full" minWidth="full" maxWidth="full"
                  aspectRatio={16 / 9} minHeight={144} maxHeight={360} flexShrink={0} background="#08080A" />
              </Show>
              <label id="video-position" width={canPlay() ? 180 : "full"} color={theme().ink} fontWeight="medium" fontSize={18}>
                {clock() + "s · " + playbackStatus()}
              </label>
              {/* Clearing a track can precede the decoder's next caption sample. */}
              <Show when={canPlay() && state().surface && state().subtitle_loaded !== false && !hidden() && state().caption}>
                <label id="video-caption-text" width={220} minWidth={0} flexGrow={1} color={theme().ink}>
                  {state().caption}
                </label>
              </Show>
              <label id="video-current" width="full" fontWeight="semibold" fontSize={20} color={theme().ink}>
                {"Current · " + current()?.name}
              </label>
              <Show when={unlisted()}>
                <label id="video-source-help" width="full" role="status" color={theme().warn} fontSize={14}>
                  If the video moved, put it back at the path above in Cavetto Home and press Play.
                  Keep this entry to retain your position and subtitles.
                </label>
              </Show>
              <Show when={canPlay() && !state().surface}>
                <label id="video-device" color={theme().muted} fontSize={14}>
                  Leaving this page saves the position and stops playback.
                </label>
              </Show>
              <Show when={canPlay() && state().surface && state().audio_missing}>
                <label id="video-audio-unavailable" color={theme().muted}>No audio output available. Reconnect your audio device and reopen this video.</label>
              </Show>
            </row>
            <Show when={seekTarget()} keyed>
              {target => <SeekControls target={target} />}
            </Show>
          </column>
        </Show>
        <column width={270} flexGrow={1} flexShrink={1} minWidth={214} radius={12}
          padding={14} gap={12} background={theme().group}>
          <MediaImport id="video" candidates={files} available={!!state().available?.length} onImport={importVideo} />
          <Show when={unlisted() && !state().receipt} fallback={
            <MediaFeedback id="video" status={state().status} receipt={state().receipt} />
          }>
            <label id="video-status" width="full" role="status" color={theme().muted} fontSize={13}>
              {state().status || "Current video not listed."}
            </label>
          </Show>
          <panel height={1} width="full" background={theme().line} />
          <Show when={candidate()} fallback={
            <label id="video-empty" color={theme().muted}>No videos in the playlist.</label>
          }>
            <Heading level={3}>Playlist</Heading>
            <Show when={state().playlist.length > 1}>
              <WorkList id="video" items={state().playlist} selected={candidate()}
                itemKey={entry => entry.id} title={(entry: VideoItem) => entry.name}
                rowLabel={entry => titles().get(entry.id)?.row ?? entry.name}
                placeholder="Search videos" onPick={choose} />
              <row flexWrap={true} gap={6}>
                <Action id="video-prev" compact onClick={() => move(-1)}>Previous item</Action>
                <Action id="video-next" compact onClick={() => move(1)}>Next item</Action>
              </row>
            </Show>
            <label id="video-title" color={theme().muted} fontSize={14}>{"In playlist · " + candidate()?.name}</label>
            <Show when={selectTarget()} keyed>
              {target => (
                <Action id="video-select" primary onClick={() => {
                  flush();
                  if (selectTarget() !== target) return;
                  removal().cancel();
                  request("video_select", { id: target.id });
                }}>Select video</Action>
              )}
            </Show>
            <RemoveItem id="video" removal={removal} label="Remove from playlist"
              warning={"Remove " + candidate()?.name + " from the playlist? This clears its saved position and subtitles. The file in Home stays."} />
          </Show>
          <Show when={subtitleTarget()} keyed>
            {target => {
              const captions = createCursor(() => state().subtitle_files ?? [], file => file, target.path);
              function candidateFile() {
                const file = captions.item();
                // Even a lone file may be unrelated to the restored copy.
                if (state().subtitle_loaded && target.path() !== file) return;
                return file;
              }
              const path = createMemo(candidateFile);
              const loaded = createMemo(() => !!state().subtitle_loaded);
              const latest = createMemo(() => {
                const file = state().recentImport;
                return file && state().subtitle_files?.includes(file) ? file : undefined;
              });
              // The same file may still be listed after it stops being the
              // neighbor or suggestion. Ignore ticks that keep both ends.
              function option(resolve: () => string | undefined) {
                const proposed = createMemo(resolve);
                return createMemo(() => {
                  const file = proposed(), candidate = path();
                  return file && file !== candidate
                    ? { file, candidate, chosen: target.path(), loaded: loaded() } : undefined;
                });
              }
              const latestTarget = option(latest);
              const previousTarget = option(() => neighbor(-1));
              const nextTarget = option(() => neighbor(1));
              const loneTarget = option(() => !latest() && captions.count() === 1 && !path()
                ? captions.item() : undefined);
              function choose(binding: typeof latestTarget, choice: NonNullable<ReturnType<typeof latestTarget>>) {
                if (active() && binding() === choice) target.choose(choice.file);
              }
              // Replacing a restored track needs a new press, even for the same path.
              const loadTarget = createMemo(() => {
                const file = path();
                return file ? { file, replace: loaded() } : undefined;
              });
              function active() {
                flush();
                return subtitleTarget() === target;
              }
              function pick(file: string) {
                if (active() && state().subtitle_files?.includes(file)) target.choose(file);
              }
              function neighbor(delta: -1 | 1) {
                if (captions.count() < 2) return;
                return path() ? captions.neighbor(delta)
                  : state().subtitle_files?.at(delta === 1 ? 0 : -1);
              }
              function load(choice: NonNullable<ReturnType<typeof loadTarget>>) {
                if (!active() || loadTarget() !== choice) return;
                target.choose(choice.file);
                request("video_subtitle_file", { path: choice.file });
              }
              function clear() {
                if (active() && state().subtitle_loaded) request("video_subtitle_clear");
              }
              return (
                <column gap={9} minWidth={0}>
                  <panel height={1} width="full" background={theme().line} />
                  <Heading id="video-subtitle-target" level={3}>{"Subtitles for " + current()?.name}</Heading>
                  <label id="video-subtitle-state" color={theme().muted} fontSize={14}>
                    {hidden() ? "Subtitles hidden"
                      : state().subtitle_invalid ? "Saved subtitles cannot be displayed. Replace or clear this track."
                      : state().subtitle_loaded ? "Subtitles loaded" : candidateFile()
                      ? "Load a subtitle file for the current video." : "Add a local SRT or VTT file to Home for subtitles."}
                  </label>
                  <Show when={captions.count() > 0}>
                    <label id="video-caption-file" color={theme().ink}>
                      {candidateFile() ? "File to load · " + candidateFile() : "Choose a replacement file."}
                    </label>
                  </Show>
                  <Show when={latest()} keyed>{file => (
                    <row gap={6} align="center" flexWrap={true}>
                      <label id="video-subtitle-latest" minWidth={0} flexShrink={1} color={theme().muted} fontSize={14}>
                        {path() === file ? "Latest from Files" : "Latest from Files · " + file}
                      </label>
                      <Show when={latestTarget()} keyed>{choice => (
                        <Button id="video-subtitle-use-latest" size="sm" variant="outline" theme={theme().name}
                          name="Use latest subtitle from Files" label="Use latest"
                          onClick={() => choose(latestTarget, choice)} />
                      )}</Show>
                    </row>
                  )}</Show>
                  <Show when={loneTarget()} keyed>
                    {choice => <Action id="caption-pick-0" quiet onClick={() => choose(loneTarget, choice)}>{choice.file}</Action>}
                  </Show>
                  <Show when={captions.count() > 1}>
                    <WorkList id="caption" items={state().subtitle_files ?? []} selected={candidateFile()}
                      itemKey={file => file} title={(file: string) => file} fullTitles={true}
                      placeholder="Search subtitles" onPick={pick} />
                  </Show>
                  <Show when={captions.count() > 0 || state().subtitle_loaded}>
                    <row flexWrap={true} gap={8}>
                      <Show when={previousTarget()} keyed>
                        {choice => <Button id="video-caption-prev" size="sm" variant="outline" theme={theme().name}
                          name="Previous subtitle" label="Previous subtitle" onClick={() => choose(previousTarget, choice)} />}
                      </Show>
                      <Show when={nextTarget()} keyed>
                        {choice => <Button id="video-caption-next" size="sm" variant="outline" theme={theme().name}
                          name="Next subtitle" label="Next subtitle" onClick={() => choose(nextTarget, choice)} />}
                      </Show>
                      <Show when={loadTarget()} keyed>
                        {choice => (
                          <Action id="video-subtitle" onClick={() => load(choice)}>
                            {choice.replace ? "Replace subtitles" : "Load subtitles"}
                          </Action>
                        )}
                      </Show>
                      <Show when={state().subtitle_loaded}>
                        <Action id="video-clear-subtitle" onClick={clear}>Clear subtitles</Action>
                      </Show>
                      <Show when={visibilityTarget()} keyed>
                        {choice => (
                          <Action id="video-toggle-subtitle" onClick={() => {
                            if (!active() || choice.target !== target || visibilityTarget() !== choice) return;
                            if (state().playback === "local") target.setHidden(!choice.hidden);
                            else request("video_subtitle_visibility", { id: target.id, hidden: !choice.hidden });
                          }}>
                            {choice.hidden ? "Show subtitles" : "Hide subtitles"}
                          </Action>
                        )}
                      </Show>
                    </row>
                  </Show>
                </column>
              );
            }}
          </Show>
        </column>
      </row>
    </column>
  );
});
