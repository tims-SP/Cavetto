// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { Show } from "solid-js";
import { start, Heading, Action } from "./app.tsx";
import { createCursor, createImportCursor, createRemoval, receiptText } from "./media-selection.ts";

interface VideoItem {
  id: string;
  name: string;
  title: string;
}

interface VideoState {
  playlist: VideoItem[];
  available?: string[];
  current?: string | null;
  position: number;
  playing: boolean;
  opening?: boolean;
  pausing?: boolean;
  playback?: "local" | "browser" | "unsupported";
  surface?: boolean;
  subtitle_capable?: boolean;
  subtitle_files?: string[];
  subtitle_loaded?: boolean;
  status?: string;
  receipt?: Record<string, unknown> | null;
}

start<VideoState>({ playlist: [], available: [], current: null, position: 0, playing: false }, (state, request) => {
  const files = createImportCursor(() => state().available, () => state().playlist);
  const playlist = createCursor(() => state().playlist, video => video.id, () => state().current);
  const candidate = playlist.item;
  const current = () => state().playlist.find(video => video.id === state().current);
  const captions = createCursor(() => state().subtitle_files ?? [], file => file);
  const removal = createRemoval(candidate, id => request("video_remove", { id }));
  const canPlay = () => state().playback === "local" || state().playback === "browser";
  const transition = () => state().pausing ? "Pausing…" : state().opening ? "Opening…" : "";
  const playbackStatus = () => canPlay()
    ? transition() || (state().playing ? "Playing" : "Paused")
    : "Playback unavailable on this host";
  function importVideo() {
    const path = files.item();
    if (!path) return;
    removal.cancel();
    playlist.follow();
    request("video_import", { path });
  }
  function move(step: -1 | 1) {
    removal.cancel();
    playlist.move(step);
  }
  function switchVideo(step: -1 | 1) {
    removal.cancel();
    playlist.pin();
    if (step === 1) request("video_next");
    else request("video_previous");
  }
  function loadCaptions() {
    const path = captions.item();
    if (path) request("video_subtitle_file", { path });
  }
  return (
    <column id="video" gap={8} minWidth={0}>
      <Heading>Video player</Heading>
      <label id="video-candidate" color="#5C6F6B">{files.item() ??
        (state().available?.length ? "All available videos added." : "Place a video in the library to add.")}</label>
      <row flexWrap={true} gap={8}>
        <Show when={files.item()}>
          <Action id="video-import" primary onClick={importVideo}>Add video</Action>
        </Show>
        <Show when={files.count() > 1}>
          <Action id="video-file-prev" onClick={() => files.move(-1)}>Previous file</Action>
          <Action id="video-file-next" onClick={() => files.move(1)}>Next file</Action>
        </Show>
      </row>
      <label id="video-count" color="#46655F">{"Playlist · " + playlist.count()}</label>
      <Show when={candidate()} fallback={<label color="#536B66">No videos in the playlist.</label>}>
        <label id="video-title" fontSize={18} color="#163F36">{"In playlist · " + candidate()?.name}</label>
        <row flexWrap={true} gap={8}>
          <Show when={playlist.count() > 1}>
            <Action id="video-prev" onClick={() => move(-1)}>Previous item</Action>
            <Action id="video-next" onClick={() => move(1)}>Next item</Action>
          </Show>
          <Show when={candidate()?.id !== state().current}>
            <Action id="video-select" primary onClick={() => request("video_select", { id: candidate()?.id })}>Select video</Action>
          </Show>
          <Show when={!removal.pending()}>
            <Action id="video-remove" onClick={removal.ask}>Remove from playlist</Action>
          </Show>
        </row>
        <Show when={removal.pending()}>
          <label color="#784133">{"Remove " + candidate()?.name + " from the playlist? The file in Home stays."}</label>
          <row flexWrap={true} gap={8}>
            <Action id="video-remove-cancel" onClick={removal.cancel}>Cancel</Action>
            <Action id="video-remove-confirm" onClick={removal.confirm}>Confirm removal</Action>
          </row>
        </Show>
      </Show>
      <Show when={current()}>
        <label id="video-current" color="#163F36">{"Current · " + current()?.name}</label>
        <Show when={state().playback === "browser" && state().surface}>
          <panel id="video-output" width="full" height={172} flexShrink={0} background="#14262B" />
        </Show>
        <label id="video-position" color="#46655F">{state().position.toFixed(1) + "s · " + playbackStatus()}</label>
        <row flexWrap={true} gap={8}>
          <Show when={canPlay() && transition()}>
            <label width={78} color="#536B66">{transition()}</label>
          </Show>
          <Show when={canPlay() && !transition() && !state().playing}>
            <Action id="video-play" primary onClick={() => request("video_play")}>Play</Action>
          </Show>
          <Show when={canPlay() && !transition() && state().playing}>
            <Action id="video-pause" primary onClick={() => request("video_pause")}>Pause</Action>
          </Show>
          <Show when={state().position > 0}>
            <Action id="video-back" onClick={() => request("video_seek", { position: Math.max(0, state().position - 10) })}>Back 10s</Action>
          </Show>
          <Show when={state().position < 86400}>
            <Action id="video-forward" onClick={() => request("video_seek", { position: Math.min(86400, state().position + 10) })}>Forward 10s</Action>
          </Show>
          <Show when={playlist.count() > 1}>
            <Action id="video-playlist-previous" onClick={() => switchVideo(-1)}>Previous video</Action>
            <Action id="video-playlist-next" onClick={() => switchVideo(1)}>Next video</Action>
          </Show>
        </row>
        <Show when={canPlay() && state().subtitle_capable !== false}>
          <label id="video-subtitle-state" color="#46655F">
            {state().subtitle_loaded ? "Subtitles loaded" : captions.item()
              ? "Load a subtitle file for the current video." : "Add a local SRT or VTT file to Home for subtitles."}
          </label>
          <Show when={captions.item()}>
            <label id="video-caption-file" color="#163F36">{captions.item()}</label>
          </Show>
          <Show when={captions.item() || state().subtitle_loaded}>
            <row flexWrap={true} gap={8}>
              <Show when={captions.count() > 1}>
                <Action id="video-caption-prev" onClick={() => captions.move(-1)}>Previous subtitle</Action>
                <Action id="video-caption-next" onClick={() => captions.move(1)}>Next subtitle</Action>
              </Show>
              <Show when={captions.item()}>
                <Action id="video-subtitle" onClick={loadCaptions}>Load subtitles</Action>
              </Show>
              <Show when={state().subtitle_loaded}>
                <Action id="video-clear-subtitle" onClick={() => request("video_subtitle_clear")}>Clear subtitles</Action>
              </Show>
            </row>
          </Show>
        </Show>
      </Show>
      <label id="video-status" color="#30564F">{state().status || "Ready"}</label>
      <Show when={state().receipt}>
        <label id="video-receipt" value={JSON.stringify(state().receipt)} color="#145E52">{receiptText(state().receipt)}</label>
      </Show>
    </column>
  );
});
