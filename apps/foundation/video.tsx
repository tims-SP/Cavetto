// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { start, Heading, Action } from "./app.tsx";
import { Show, createSignal } from "solid-js";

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
  subtitle_loaded?: boolean;
  status?: string;
  receipt?: Record<string, unknown> | null;
}

const SAMPLE_SUBTITLE = "1\n00:00:01,000 --> 00:00:03,000\nSample subtitle\n";

start<VideoState>({ playlist: [], available: [], current: null, position: 0, playing: false }, (state, request) => {
  const [pos, setPos] = createSignal(0);
  const count = () => state().playlist.length;
  const item = () => count() ? state().playlist[pos() % count()] : undefined;
  const current = () => state().playlist.find(entry => entry.id === state().current);
  const move = (delta: number) => count() && setPos((pos() + delta + count()) % count());
  const nextImport = () => (state().available || [])[0] || "";
  return (
    <column id="video" gap={8} minWidth={0}>
      <Heading>Video player</Heading>
      <label id="video-count" color="#46655F">{`Playlist · ${count()}`}</label>
      <label id="video-candidate" color="#5C6F6B">{nextImport() || "Place a video in the library to add."}</label>
      <row flexWrap={true} gap={8}>
        <Action id="video-import" onClick={() => request("video_import", { path: nextImport() })}>Add video</Action>
        <Action id="video-prev" onClick={() => move(-1)}>Previous item</Action>
        <Action id="video-next" onClick={() => move(1)}>Next item</Action>
        <Action id="video-select" onClick={() => request("video_select", { id: item()?.id })}>Select</Action>
      </row>
      <Show when={item()} fallback={<label color="#536B66">No videos in the playlist.</label>}>
        <label id="video-title" fontSize={18} color="#163F36">{`Candidate · ${item()?.title}`}</label>
      </Show>
      <Show when={current()}>
        <label id="video-current" color="#163F36">{`Current · ${current()?.title}`}</label>
        <row flexWrap={true} gap={8}>
          <Action id="video-playlist-previous" onClick={() => request("video_previous")}>Previous video</Action>
          <Action id="video-playlist-next" onClick={() => request("video_next")}>Next video</Action>
        </row>
      </Show>
      <label id="video-position" color="#46655F">{`${Number(state().position || 0).toFixed(1)}s · ${state().playing ? "Playing" : "Paused"}`}</label>
      <row flexWrap={true} gap={8}>
        <Action id="video-play" primary onClick={() => request("video_play")}>Play</Action>
        <Action id="video-pause" onClick={() => request("video_pause")}>Pause</Action>
        <Action id="video-back" onClick={() => request("video_seek", { position: Math.max(0, Number(state().position || 0) - 10) })}>Back 10s</Action>
        <Action id="video-forward" onClick={() => request("video_seek", { position: Number(state().position || 0) + 10 })}>Forward 10s</Action>
        <Action id="video-subtitle" onClick={() => request("video_subtitle", { text: SAMPLE_SUBTITLE })}>
          {state().subtitle_loaded ? "Subtitle loaded" : "Load subtitle"}
        </Action>
        <Action id="video-remove" onClick={() => request("video_remove", { id: item()?.id })}>Remove candidate</Action>
      </row>
      <Show when={state().receipt}>
        <label id="video-receipt" value={JSON.stringify(state().receipt)} color="#145E52">{JSON.stringify(state().receipt)}</label>
      </Show>
      <label id="video-status" color="#30564F">{state().status || "Ready"}</label>
    </column>
  );
});
