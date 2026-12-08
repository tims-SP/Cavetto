#include <emscripten.h>
#include <emscripten/heap.h>
#include <hermes/Public/RuntimeConfig.h>
#include <hermes/Public/JSOutOfMemoryError.h>
#include <hermes/hermes.h>
#include <jsi/instrumentation.h>
#include <jsi/jsi.h>

#ifdef HERMES_ENABLE_DEBUGGER
#include <hermes/DebuggerAPI.h>
#endif

#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <memory>
#include <sstream>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

using namespace facebook;

#ifndef CAVETTO_HERMES_COMMIT
#define CAVETTO_HERMES_COMMIT "d412d3bd851278712c20cca25d094e32641a0465"
#endif

namespace {

class OwnedBytes final : public jsi::Buffer {
 public:
  explicit OwnedBytes(std::vector<uint8_t> bytes) : bytes_(std::move(bytes)) {}
  size_t size() const override { return bytes_.size(); }
  const uint8_t *data() const override { return bytes_.data(); }

 private:
  std::vector<uint8_t> bytes_;
};

std::string json_escape(const std::string &s) {
  std::string out;
  out.reserve(s.size() + 8);
  out.push_back('"');
  for (unsigned char c : s) {
    switch (c) {
      case '"': out += "\\\""; break;
      case '\\': out += "\\\\"; break;
      case '\b': out += "\\b"; break;
      case '\f': out += "\\f"; break;
      case '\n': out += "\\n"; break;
      case '\r': out += "\\r"; break;
      case '\t': out += "\\t"; break;
      default:
        if (c < 0x20) {
          char buf[8];
          std::snprintf(buf, sizeof(buf), "\\u%04x", c);
          out += buf;
        } else {
          out.push_back(static_cast<char>(c));
        }
    }
  }
  out.push_back('"');
  return out;
}

double now_us() {
  return emscripten_get_now() * 1000.0;
}

EM_JS(int, js_forward_emit_json, (int32_t handle, const char *ptr, int len), {
  if (typeof globalThis.__cavettoHermesWasmOnEmit === "function") {
    const str = UTF8ToString(ptr, len);
    return globalThis.__cavettoHermesWasmOnEmit(handle, str) | 0;
  }
  return 0;
});

EM_JS(int, js_forward_emit_binary, (int32_t handle, const uint8_t *ptr, int len), {
  if (typeof globalThis.__cavettoHermesWasmOnEmitBinary === "function") {
    const view = HEAPU8.subarray(ptr, ptr + len);
    return globalThis.__cavettoHermesWasmOnEmitBinary(handle, view) | 0;
  }
  return 0;
});

EM_JS(void, js_forward_inspector_json, (int32_t handle, const char *ptr, int len), {
  if (typeof globalThis.__cavettoHermesWasmOnInspector === "function") {
    globalThis.__cavettoHermesWasmOnInspector(handle, UTF8ToString(ptr, len));
  }
});

EM_JS(int, js_capability_call_sync, (int32_t handle, const char *req_ptr, int req_len, char *out_buf, int out_cap), {
  if (typeof globalThis.__cavettoHermesWasmCapabilityCallSync === "function") {
    const res = String(globalThis.__cavettoHermesWasmCapabilityCallSync(handle, UTF8ToString(req_ptr, req_len)) || "{}");
    const written = stringToUTF8(res, out_buf, out_cap);
    return written | 0;
  }
  const fb = '{"status":"unsupported","reason":"no capability handler"}';
  stringToUTF8(fb, out_buf, out_cap);
  return fb.length | 0;
});

EM_JS(void, js_forward_console, (int32_t handle, const char *level, const char *msg), {
  if (typeof globalThis.__cavettoHermesWasmOnConsole === "function") {
    globalThis.__cavettoHermesWasmOnConsole(handle, UTF8ToString(level), UTF8ToString(msg));
  }
});

EM_JS(int, js_schedule_timer, (int32_t handle, int32_t timer_id, double delay_ms, int repeat), {
  if (typeof globalThis.__cavettoHermesWasmScheduleTimer === "function") {
    return globalThis.__cavettoHermesWasmScheduleTimer(handle, timer_id, delay_ms, repeat) | 0;
  }
  return 0;
});

EM_JS(void, js_clear_timer, (int32_t handle, int32_t timer_id), {
  if (typeof globalThis.__cavettoHermesWasmClearTimer === "function") {
    globalThis.__cavettoHermesWasmClearTimer(handle, timer_id);
  }
});

EM_JS(int, js_schedule_raf, (int32_t handle, int32_t raf_id), {
  if (typeof globalThis.__cavettoHermesWasmScheduleRaf === "function") {
    return globalThis.__cavettoHermesWasmScheduleRaf(handle, raf_id) | 0;
  }
  return 0;
});

EM_JS(void, js_notify_async_done, (int32_t handle, const char *tag, const char *payload), {
  if (typeof globalThis.__cavettoHermesWasmOnAsyncDone === "function") {
    globalThis.__cavettoHermesWasmOnAsyncDone(handle, UTF8ToString(tag), UTF8ToString(payload));
  }
});

EM_JS(void, js_reset_host_scene, (int32_t handle), {
  if (typeof globalThis.__cavettoHermesWasmOnResetScene === "function") {
    globalThis.__cavettoHermesWasmOnResetScene(handle);
  }
});

#ifdef HERMES_ENABLE_DEBUGGER
EM_JS(int, js_wait_for_debug_command, (int32_t handle, const char *snap_ptr, int snap_len, char *act_buf, int act_cap), {
  if (typeof globalThis.__cavettoHermesWasmWaitDebugPause === "function") {
    const act = String(globalThis.__cavettoHermesWasmWaitDebugPause(handle, UTF8ToString(snap_ptr, snap_len)) || "continue");
    stringToUTF8(act, act_buf, act_cap);
    return 1;
  }
  stringToUTF8("continue", act_buf, act_cap);
  return 0;
});

std::string pause_reason_str(facebook::hermes::debugger::PauseReason r) {
  using PR = facebook::hermes::debugger::PauseReason;
  switch (r) {
    case PR::ScriptLoaded: return "script_loaded";
    case PR::DebuggerStatement: return "debugger_statement";
    case PR::Breakpoint: return "breakpoint";
    case PR::StepFinish: return "step_finish";
    case PR::Exception: return "exception";
    case PR::AsyncTriggerImplicit: return "async_implicit";
    case PR::AsyncTriggerExplicit: return "interrupt";
    case PR::EvalComplete: return "eval_complete";
  }
  return "unknown";
}

std::string jsi_value_to_json(jsi::Runtime &rt, const jsi::Value &val) {
  if (val.isUndefined()) return R"({"kind":"undefined"})";
  if (val.isNull()) return R"({"kind":"null"})";
  if (val.isBool()) {
    return std::string(R"({"kind":"boolean","value":)") + (val.getBool() ? "true}" : "false}");
  }
  if (val.isNumber()) {
    std::ostringstream os;
    os << val.asNumber();
    return std::string(R"({"kind":"number","value":)") + os.str() + "}";
  }
  if (val.isString()) {
    try {
      return std::string(R"({"kind":"string","value":)") + json_escape(val.asString(rt).utf8(rt)) + "}";
    } catch (...) {
      return R"({"kind":"string","value":"[unreadable]"})";
    }
  }
  if (val.isSymbol()) {
    return R"({"kind":"symbol"})";
  }
  if (val.isObject()) {
    try {
      auto obj = val.asObject(rt);
      if (obj.isFunction(rt)) return R"({"kind":"function"})";
      if (obj.isArray(rt)) return R"({"kind":"array"})";
      return R"({"kind":"object"})";
    } catch (...) {
      return R"({"kind":"object"})";
    }
  }
  return R"({"kind":"unknown"})";
}

class WasmDebugObserver final : public facebook::hermes::debugger::EventObserver {
 public:
  WasmDebugObserver(int32_t handle, facebook::hermes::HermesRuntime *rt)
      : handle_(handle), runtime_(rt) {}

  facebook::hermes::debugger::Command didPause(
      facebook::hermes::debugger::Debugger &debugger) override {
    const auto &state = debugger.getProgramState();
    last_pause_json_ = serialize_state(state);
    if (eval_pending_ &&
        state.getPauseReason() == facebook::hermes::debugger::PauseReason::EvalComplete) {
      eval_pending_ = false;
      const auto &er = state.getEvalResult();
      std::ostringstream eos;
      eos << "{\"ok\":" << (er.isException ? "false" : "true");
      if (er.isException) {
        eos << ",\"error\":" << json_escape(er.exceptionDetails.text);
      } else {
        eos << ",\"value\":" << jsi_value_to_json(*runtime_, er.value);
      }
      eos << ",\"snapshot\":" << last_pause_json_ << "}";
      if (!last_pause_json_.empty() && last_pause_json_.back() == '}') {
        last_pause_json_.pop_back();
        last_pause_json_ += ",\"evalResult\":" + eos.str() + "}";
      }
    }
    if (!hold_on_pause_) {
      return facebook::hermes::debugger::Command::continueExecution();
    }
    paused_ = true;
    char action_buf[4096] = {0};
    js_wait_for_debug_command(
        handle_,
        last_pause_json_.data(),
        static_cast<int>(last_pause_json_.size()),
        action_buf,
        sizeof(action_buf));
    paused_ = false;
    std::string act(action_buf);
    if (act.rfind("eval:", 0) == 0) {
      auto rest = act.substr(5);
      auto colon = rest.find(':');
      uint32_t frame_idx = 0;
      std::string expr = rest;
      if (colon != std::string::npos) {
        frame_idx = static_cast<uint32_t>(std::strtoul(rest.substr(0, colon).c_str(), nullptr, 10));
        expr = rest.substr(colon + 1);
      }
      eval_pending_ = true;
      return facebook::hermes::debugger::Command::eval(expr, frame_idx);
    }
    if (act == "step_over") {
      return facebook::hermes::debugger::Command::step(facebook::hermes::debugger::StepMode::Over);
    }
    if (act == "step_into") {
      return facebook::hermes::debugger::Command::step(facebook::hermes::debugger::StepMode::Into);
    }
    if (act == "step_out") {
      return facebook::hermes::debugger::Command::step(facebook::hermes::debugger::StepMode::Out);
    }
    return facebook::hermes::debugger::Command::continueExecution();
  }

  void set_hold_on_pause(bool hold) { hold_on_pause_ = hold; }
  bool is_paused() const { return paused_; }
  const std::string &last_pause_json() const { return last_pause_json_; }

 private:
  std::string serialize_state(const facebook::hermes::debugger::ProgramState &state) {
    std::ostringstream os;
    os << "{\"reason\":" << json_escape(pause_reason_str(state.getPauseReason()))
       << ",\"frames\":[";
    const auto &stack = state.getStackTrace();
    const uint32_t count = stack.callFrameCount();
    for (uint32_t fi = 0; fi < count; ++fi) {
      if (fi > 0) os << ",";
      auto frame = stack.callFrameForIndex(fi);
      os << "{\"frameIndex\":" << fi
         << ",\"functionName\":" << json_escape(frame.functionName)
         << ",\"fileName\":" << json_escape(frame.location.fileName)
         << ",\"line\":" << frame.location.line
         << ",\"column\":" << frame.location.column;
      try {
        auto thisVar = state.getVariableInfoForThis(fi);
        os << ",\"thisValue\":" << jsi_value_to_json(*runtime_, thisVar.value);
      } catch (...) {
        os << ",\"thisValue\":{\"kind\":\"unavailable\"}";
      }
      os << ",\"scopes\":[";
      try {
        auto lex = state.getLexicalInfo(fi);
        auto sc_count = lex.getScopesCount();
        for (uint32_t si = 0; si < sc_count; ++si) {
          if (si > 0) os << ",";
          os << "{\"depth\":" << si << ",\"variables\":[";
          auto vc = lex.getVariablesCountInScope(si);
          for (uint32_t vi = 0; vi < vc; ++vi) {
            if (vi > 0) os << ",";
            auto var = state.getVariableInfo(fi, si, vi);
            os << "{\"name\":" << json_escape(var.name)
               << ",\"value\":" << jsi_value_to_json(*runtime_, var.value) << "}";
          }
          os << "]}";
        }
      } catch (...) {
      }
      os << "]}";
    }
    os << "]}";
    return os.str();
  }

  int32_t handle_;
  facebook::hermes::HermesRuntime *runtime_;
  bool hold_on_pause_ = false;
  bool paused_ = false;
  bool eval_pending_ = false;
  std::string last_pause_json_;
};
#endif

struct WasmVmSlot {
  int32_t handle = 0;
  std::unique_ptr<facebook::hermes::HermesRuntime> runtime;
#ifdef HERMES_ENABLE_DEBUGGER
  std::unique_ptr<WasmDebugObserver> debug_observer;
#endif
  std::string last_error;
  uint64_t eval_count = 0;
  uint64_t emit_calls = 0;
};

int32_t g_next_handle = 1;
std::unordered_map<int32_t, std::unique_ptr<WasmVmSlot>> g_vms;
std::string g_result_scratch;

const char *set_scratch(const std::string &s) {
  g_result_scratch = s;
  return g_result_scratch.c_str();
}

void install_host_bindings(WasmVmSlot *slot, bool isolated) {
  jsi::Runtime &rt = *slot->runtime;
  int32_t handle = slot->handle;

  if (!isolated) {
    // Ensure common global self/window aliases exist inside UI Hermes Worker
    rt.global().setProperty(rt, "self", rt.global());
    rt.global().setProperty(rt, "window", rt.global());

    // 1. Real JSI mutation bridge (`cavettoEmit` & `cavettoEmitBinary`)
    auto emit_name = jsi::PropNameID::forUtf8(rt, "cavettoEmit");
    auto emit_fn = jsi::Function::createFromHostFunction(
        rt, emit_name, 1,
        [slot](jsi::Runtime &r, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
          if (count != 1 || !args[0].isString()) {
            throw jsi::JSError(r, "cavettoEmit expects one JSON string");
          }
          const std::string payload = args[0].asString(r).utf8(r);
          slot->emit_calls += 1;
          int rc = js_forward_emit_json(slot->handle, payload.data(), static_cast<int>(payload.size()));
          if (rc != 0) {
            throw jsi::JSError(r, "Host __cavettoHermesWasmOnEmit rejected batch");
          }
          return jsi::Value::undefined();
        });
    rt.global().setProperty(rt, emit_name, std::move(emit_fn));

    auto bin_name = jsi::PropNameID::forUtf8(rt, "cavettoEmitBinary");
    auto bin_fn = jsi::Function::createFromHostFunction(
        rt, bin_name, 1,
        [slot](jsi::Runtime &r, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
          if (count != 1 || !args[0].isObject() || !args[0].asObject(r).isArrayBuffer(r)) {
            throw jsi::JSError(r, "cavettoEmitBinary expects one ArrayBuffer");
          }
          auto ab = args[0].asObject(r).getArrayBuffer(r);
          slot->emit_calls += 1;
          int rc = js_forward_emit_binary(slot->handle, ab.data(r), static_cast<int>(ab.size(r)));
          if (rc != 0) {
            throw jsi::JSError(r, "Host __cavettoHermesWasmOnEmitBinary rejected batch");
          }
          return jsi::Value::undefined();
        });
    rt.global().setProperty(rt, bin_name, std::move(bin_fn));

    // 1b. Application Inspector snapshot bridge (`__cavettoInspectorPublish`)
    auto insp_name = jsi::PropNameID::forUtf8(rt, "__cavettoInspectorPublish");
    auto insp_fn = jsi::Function::createFromHostFunction(
        rt, insp_name, 2,
        [handle](jsi::Runtime &r, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
          if (count < 2) return jsi::Value::undefined();
          std::string mod_id = args[0].toString(r).utf8(r);
          auto json_obj = r.global().getPropertyAsObject(r, "JSON");
          auto str_fn = json_obj.getPropertyAsFunction(r, "stringify");
          auto s_val = str_fn.call(r, args[1]);
          std::string val_json = s_val.isString() ? s_val.asString(r).utf8(r) : "null";
          std::string envelope = std::string("{\"moduleId\":") + json_escape(mod_id) + ",\"value\":" + val_json + "}";
          js_forward_inspector_json(handle, envelope.data(), static_cast<int>(envelope.size()));
          return jsi::Value::undefined();
        });
    rt.global().setProperty(rt, insp_name, std::move(insp_fn));

    // 1c. Synchronous Host Capability call bridge (`__cavettoCapabilityCall`)
    auto cap_name = jsi::PropNameID::forUtf8(rt, "__cavettoCapabilityCall");
    auto cap_fn = jsi::Function::createFromHostFunction(
        rt, cap_name, 3,
        [handle](jsi::Runtime &r, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
          std::string cap_id = count >= 1 ? args[0].toString(r).utf8(r) : "";
          std::string action = (count >= 2 && !args[1].isUndefined() && !args[1].isNull()) ? args[1].toString(r).utf8(r) : "invoke";
          std::string args_json = "{}";
          if (count >= 3 && !args[2].isUndefined()) {
            auto json_obj = r.global().getPropertyAsObject(r, "JSON");
            auto str_fn = json_obj.getPropertyAsFunction(r, "stringify");
            auto s_val = str_fn.call(r, args[2]);
            if (s_val.isString()) args_json = s_val.asString(r).utf8(r);
          }
          std::string req = std::string("{\"capId\":") + json_escape(cap_id) +
                            ",\"action\":" + json_escape(action) +
                            ",\"args\":" + args_json + "}";
          char out_buf[8192] = {0};
          js_capability_call_sync(handle, req.data(), static_cast<int>(req.size()), out_buf, sizeof(out_buf));
          auto json_obj = r.global().getPropertyAsObject(r, "JSON");
          auto parse_fn = json_obj.getPropertyAsFunction(r, "parse");
          return parse_fn.call(r, jsi::String::createFromUtf8(r, out_buf));
        });
    rt.global().setProperty(rt, cap_name, std::move(cap_fn));
  }

  // 2. Cryptographic/structural in-VM execution proof JSI function
  auto proof_name = jsi::PropNameID::forUtf8(rt, "cavettoVmProof");
  auto proof_fn = jsi::Function::createFromHostFunction(
      rt, proof_name, 0,
      [handle, isolated](jsi::Runtime &r, const jsi::Value &, const jsi::Value *, size_t) -> jsi::Value {
        auto obj = jsi::Object(r);
        obj.setProperty(r, "engine", jsi::String::createFromUtf8(r, "hermes-wasm"));
        obj.setProperty(r, "vmMode", jsi::String::createFromUtf8(r, "full"));
        obj.setProperty(r, "hermesCommit", jsi::String::createFromUtf8(r, CAVETTO_HERMES_COMMIT));
        obj.setProperty(r, "bytecodeVersion", jsi::Value(99));
        obj.setProperty(r, "vmHandle", jsi::Value(static_cast<int>(handle)));
        obj.setProperty(r, "inHermesRuntime", jsi::Value(true));
        obj.setProperty(r, "evalSourceSupported", jsi::Value(true));
        obj.setProperty(r, "isolated", jsi::Value(isolated));
#ifdef HERMES_ENABLE_DEBUGGER
        obj.setProperty(r, "debuggerEnabled", jsi::Value(true));
#else
        obj.setProperty(r, "debuggerEnabled", jsi::Value(false));
#endif
        return obj;
      });
  rt.global().setProperty(rt, proof_name, std::move(proof_fn));

  // 3. Real sub-millisecond performance.now() backed by emscripten_get_now()
  auto perf = jsi::Object(rt);
  auto now_name = jsi::PropNameID::forUtf8(rt, "now");
  auto now_fn = jsi::Function::createFromHostFunction(
      rt, now_name, 0,
      [](jsi::Runtime &, const jsi::Value &, const jsi::Value *, size_t) -> jsi::Value {
        return jsi::Value(emscripten_get_now());
      });
  perf.setProperty(rt, now_name, std::move(now_fn));
  rt.global().setProperty(rt, "performance", std::move(perf));

  // 4. Console bridge
  auto console_obj = jsi::Object(rt);
  for (const char *lvl : {"log", "info", "warn", "error", "debug"}) {
    auto mid = jsi::PropNameID::forUtf8(rt, lvl);
    std::string level_str(lvl);
    auto mfn = jsi::Function::createFromHostFunction(
        rt, mid, 0,
        [handle, level_str](jsi::Runtime &r, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
          std::string msg;
          for (size_t i = 0; i < count; ++i) {
            if (i > 0) msg.push_back(' ');
            try {
              msg += args[i].toString(r).utf8(r);
            } catch (...) {
              msg += "[unprintable]";
            }
          }
          js_forward_console(handle, level_str.c_str(), msg.c_str());
          return jsi::Value::undefined();
        });
    console_obj.setProperty(rt, mid, std::move(mfn));
  }
  rt.global().setProperty(rt, "console", std::move(console_obj));

  // 5. Timers forwarded to Worker scheduler
  auto timer_seq = std::make_shared<int32_t>(1);
  auto st_name = jsi::PropNameID::forUtf8(rt, "setTimeout");
  auto st_fn = jsi::Function::createFromHostFunction(
      rt, st_name, 2,
      [handle, timer_seq](jsi::Runtime &r, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
        if (count < 1 || !args[0].isObject() || !args[0].asObject(r).isFunction(r)) {
          return jsi::Value(0);
        }
        int32_t id = (*timer_seq)++;
        double delay_ms = (count >= 2 && args[1].isNumber()) ? args[1].asNumber() : 0.0;
        auto registry = r.global().getProperty(r, "__cavettoTimerCallbacks");
        if (!registry.isObject()) {
          auto obj = jsi::Object(r);
          r.global().setProperty(r, "__cavettoTimerCallbacks", obj);
          registry = r.global().getProperty(r, "__cavettoTimerCallbacks");
        }
        registry.asObject(r).setProperty(r, std::to_string(id).c_str(), args[0]);
        js_schedule_timer(handle, id, delay_ms, 0);
        return jsi::Value(id);
      });
  rt.global().setProperty(rt, st_name, std::move(st_fn));

  auto ct_name = jsi::PropNameID::forUtf8(rt, "clearTimeout");
  auto ct_fn = jsi::Function::createFromHostFunction(
      rt, ct_name, 1,
      [handle](jsi::Runtime &r, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
        if (count >= 1 && args[0].isNumber()) {
          int32_t id = static_cast<int32_t>(args[0].asNumber());
          auto registry = r.global().getProperty(r, "__cavettoTimerCallbacks");
          if (registry.isObject()) {
            registry.asObject(r).setProperty(r, std::to_string(id).c_str(), jsi::Value::undefined());
          }
          js_clear_timer(handle, id);
        }
        return jsi::Value::undefined();
      });
  rt.global().setProperty(rt, ct_name, std::move(ct_fn));

  auto qm_name = jsi::PropNameID::forUtf8(rt, "queueMicrotask");
  auto qm_fn = jsi::Function::createFromHostFunction(
      rt, qm_name, 1,
      [](jsi::Runtime &r, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
        if (count >= 1 && args[0].isObject() && args[0].asObject(r).isFunction(r)) {
          auto promise_ctor = r.global().getPropertyAsObject(r, "Promise");
          auto resolve = promise_ctor.getPropertyAsFunction(r, "resolve");
          auto p = resolve.callWithThis(r, promise_ctor).asObject(r);
          auto then_fn = p.getPropertyAsFunction(r, "then");
          then_fn.callWithThis(r, p, args[0]);
        }
        return jsi::Value::undefined();
      });
  rt.global().setProperty(rt, qm_name, std::move(qm_fn));

  if (!isolated) {
    auto raf_seq = std::make_shared<int32_t>(1);
    auto raf_name = jsi::PropNameID::forUtf8(rt, "requestAnimationFrame");
    auto raf_fn = jsi::Function::createFromHostFunction(
        rt, raf_name, 1,
        [handle, raf_seq](jsi::Runtime &r, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
          if (count < 1 || !args[0].isObject() || !args[0].asObject(r).isFunction(r)) {
            return jsi::Value(0);
          }
          int32_t id = (*raf_seq)++;
          auto registry = r.global().getProperty(r, "__cavettoRafCallbacks");
          if (!registry.isObject()) {
            auto obj = jsi::Object(r);
            r.global().setProperty(r, "__cavettoRafCallbacks", obj);
            registry = r.global().getProperty(r, "__cavettoRafCallbacks");
          }
          registry.asObject(r).setProperty(r, std::to_string(id).c_str(), args[0]);
          js_schedule_raf(handle, id);
          return jsi::Value(id);
        });
    rt.global().setProperty(rt, raf_name, std::move(raf_fn));

    auto done_name = jsi::PropNameID::forUtf8(rt, "__cavettoAsyncDone");
    auto done_fn = jsi::Function::createFromHostFunction(
        rt, done_name, 2,
        [handle](jsi::Runtime &r, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
          std::string tag = (count >= 1) ? args[0].toString(r).utf8(r) : "async";
          std::string payload = (count >= 2) ? args[1].toString(r).utf8(r) : "{}";
          js_notify_async_done(handle, tag.c_str(), payload.c_str());
          return jsi::Value::undefined();
        });
    rt.global().setProperty(rt, done_name, std::move(done_fn));

    auto reset_name = jsi::PropNameID::forUtf8(rt, "cavettoResetHostScene");
    auto reset_fn = jsi::Function::createFromHostFunction(
        rt, reset_name, 0,
        [handle](jsi::Runtime &, const jsi::Value &, const jsi::Value *, size_t) -> jsi::Value {
          js_reset_host_scene(handle);
          return jsi::Value::undefined();
        });
    rt.global().setProperty(rt, reset_name, std::move(reset_fn));
  }
}

WasmVmSlot *get_slot(int32_t handle) {
  auto it = g_vms.find(handle);
  if (it == g_vms.end()) return nullptr;
  return it->second.get();
}

std::string heap_info_json(jsi::Runtime &rt) {
  auto info = rt.instrumentation().getHeapInfo(false);
  std::ostringstream os;
  os << "{";
  bool first = true;
  for (const auto &kv : info) {
    if (!first) os << ",";
    first = false;
    os << json_escape(kv.first) << ":" << kv.second;
  }
  os << ",\"wasm_linear_memory_bytes\":" << static_cast<uint64_t>(emscripten_get_heap_size());
  os << "}";
  return os.str();
}

} // namespace

extern "C" {

EMSCRIPTEN_KEEPALIVE
const char *cavetto_hermes_wasm_build_info() {
  std::ostringstream os;
  os << "{\"engine\":\"hermes-wasm\""
     << ",\"vm_mode\":\"full\""
     << ",\"eval_source_supported\":true"
     << ",\"hermes_commit\":" << json_escape(CAVETTO_HERMES_COMMIT)
     << ",\"bytecode_version\":99"
#ifdef HERMES_ENABLE_DEBUGGER
     << ",\"debugger_supported\":true"
#else
     << ",\"debugger_supported\":false"
#endif
     << ",\"wasm_linear_memory_bytes\":" << static_cast<uint64_t>(emscripten_get_heap_size())
     << "}";
  return set_scratch(os.str());
}

EMSCRIPTEN_KEEPALIVE
int32_t cavetto_hermes_wasm_create(
    uint32_t init_heap_mb,
    uint32_t max_heap_mb,
    int32_t enable_eval,
    int32_t isolated) {
  auto builder = ::hermes::vm::RuntimeConfig::Builder()
                     .withEnableEval(enable_eval != 0)
                     .withMicrotaskQueue(true)
                     .withAsyncBreakCheckInEval(true)
                     .withES6BlockScoping(true);
  if (init_heap_mb > 0 || max_heap_mb > 0) {
    auto gc_builder = ::hermes::vm::GCConfig::Builder();
    if (init_heap_mb > 0) {
      gc_builder.withInitHeapSize(static_cast<::hermes::vm::gcheapsize_t>(init_heap_mb) * 1024u * 1024u);
    }
    if (max_heap_mb > 0) {
      gc_builder.withMaxHeapSize(static_cast<::hermes::vm::gcheapsize_t>(max_heap_mb) * 1024u * 1024u);
    }
    builder.withGCConfig(gc_builder.build());
  }
  auto runtime = facebook::hermes::makeHermesRuntimeNoThrow(builder.build());
  if (!runtime) {
    return -1;
  }
  auto slot = std::make_unique<WasmVmSlot>();
  slot->handle = g_next_handle++;
  slot->runtime = std::move(runtime);
#ifdef HERMES_ENABLE_DEBUGGER
  slot->debug_observer = std::make_unique<WasmDebugObserver>(slot->handle, slot->runtime.get());
  slot->runtime->getDebugger().setIsDebuggerAttached(true);
  slot->runtime->getDebugger().setEventObserver(slot->debug_observer.get());
#endif
  install_host_bindings(slot.get(), isolated != 0);
  int32_t handle = slot->handle;
  g_vms.emplace(handle, std::move(slot));
  return handle;
}

EMSCRIPTEN_KEEPALIVE
void cavetto_hermes_wasm_destroy(int32_t handle) {
#ifdef HERMES_ENABLE_DEBUGGER
  if (WasmVmSlot *slot = get_slot(handle)) {
    if (slot->runtime) {
      slot->runtime->getDebugger().setEventObserver(nullptr);
    }
  }
#endif
  g_vms.erase(handle);
}

EMSCRIPTEN_KEEPALIVE
const char *cavetto_hermes_wasm_eval_hbc(int32_t handle, const uint8_t *bytes, int len) {
  WasmVmSlot *slot = get_slot(handle);
  if (!slot || !slot->runtime || !bytes || len <= 0) {
    return set_scratch(R"({"ok":false,"failure_kind":"invalid_args","error":"invalid vm handle or empty HBC"})");
  }
  if (len < 12) {
    return set_scratch(R"({"ok":false,"failure_kind":"invalid_hbc","error":"HBC buffer shorter than header"})");
  }
  const uint32_t version = static_cast<uint32_t>(bytes[8]) |
                           (static_cast<uint32_t>(bytes[9]) << 8) |
                           (static_cast<uint32_t>(bytes[10]) << 16) |
                           (static_cast<uint32_t>(bytes[11]) << 24);
  const bool valid_magic = (bytes[0] == 0xc6 && bytes[1] == 0x1f && bytes[2] == 0xbc && bytes[3] == 0x03);
  if (!valid_magic || version != 99) {
    std::ostringstream os;
    os << "{\"ok\":false,\"failure_kind\":\"bytecode_version_mismatch\",\"bytecode_version\":" << version
       << ",\"error\":\"Expected HBC v99 magic c61fbc03\"}";
    return set_scratch(os.str());
  }

  double t0 = now_us();
  try {
    std::vector<uint8_t> copy(bytes, bytes + len);
    auto buf = std::make_shared<OwnedBytes>(std::move(copy));
    jsi::Value val = slot->runtime->evaluateJavaScript(buf, "<cavetto-wasm-hbc>");
    slot->runtime->drainMicrotasks();
    double eval_us = now_us() - t0;
    slot->eval_count += 1;
    std::string out_str = val.isUndefined() ? "undefined" : val.toString(*slot->runtime).utf8(*slot->runtime);
    std::ostringstream os;
    os << "{\"ok\":true"
       << ",\"bytecode_version\":99"
       << ",\"eval_us\":" << eval_us
       << ",\"emit_calls\":" << slot->emit_calls
       << ",\"result\":" << json_escape(out_str)
       << ",\"proof\":{\"engine\":\"hermes-wasm\",\"vm_mode\":\"full\",\"hermes_commit\":" << json_escape(CAVETTO_HERMES_COMMIT)
       << ",\"bytecode_version\":99,\"inHermesRuntime\":true,\"eval_source_supported\":true,\"vm_handle\":" << handle << ",\"eval_count\":" << slot->eval_count << "}"
       << "}";
    return set_scratch(os.str());
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    return set_scratch(R"({"ok":false,"failure_kind":"oom","error":"Hermes JSOutOfMemoryError"})");
  } catch (const jsi::JSError &err) {
    std::ostringstream os;
    os << "{\"ok\":false,\"failure_kind\":\"js_error\",\"error\":" << json_escape(err.getMessage()) << "}";
    return set_scratch(os.str());
  } catch (const std::exception &err) {
    std::ostringstream os;
    os << "{\"ok\":false,\"failure_kind\":\"cpp_exception\",\"error\":" << json_escape(err.what()) << "}";
    return set_scratch(os.str());
  }
}

EMSCRIPTEN_KEEPALIVE
const char *cavetto_hermes_wasm_eval_source(
    int32_t handle,
    const uint8_t *bytes,
    int len,
    const char *source_url) {
  WasmVmSlot *slot = get_slot(handle);
  if (!slot || !slot->runtime || !bytes || len <= 0) {
    return set_scratch(R"({"ok":false,"failure_kind":"invalid_args","error":"invalid vm handle or empty JS source"})");
  }
  const std::string url = (source_url && source_url[0] != '\0')
      ? std::string(source_url)
      : std::string("<cavetto-wasm-js>");
  double t0 = now_us();
  try {
    std::vector<uint8_t> copy(bytes, bytes + len);
    auto buf = std::make_shared<OwnedBytes>(std::move(copy));
    jsi::Value val = slot->runtime->evaluateJavaScript(buf, url);
    slot->runtime->drainMicrotasks();
    double eval_us = now_us() - t0;
    slot->eval_count += 1;
    std::string out_str = val.isUndefined() ? "undefined" : val.toString(*slot->runtime).utf8(*slot->runtime);
    std::ostringstream os;
    os << "{\"ok\":true"
       << ",\"eval_us\":" << eval_us
       << ",\"result\":" << json_escape(out_str)
       << ",\"proof\":{\"engine\":\"hermes-wasm\",\"vm_mode\":\"full\",\"hermes_commit\":" << json_escape(CAVETTO_HERMES_COMMIT)
       << ",\"bytecode_version\":99,\"inHermesRuntime\":true,\"eval_source_supported\":true,\"vm_handle\":" << handle << ",\"eval_count\":" << slot->eval_count << "}"
       << "}";
    return set_scratch(os.str());
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    return set_scratch(R"({"ok":false,"failure_kind":"oom","error":"Hermes JSOutOfMemoryError"})");
  } catch (const jsi::JSError &err) {
    std::ostringstream os;
    os << "{\"ok\":false,\"failure_kind\":\"js_error\",\"error\":" << json_escape(err.getMessage()) << "}";
    return set_scratch(os.str());
  } catch (const std::exception &err) {
    std::ostringstream os;
    os << "{\"ok\":false,\"failure_kind\":\"cpp_exception\",\"error\":" << json_escape(err.what()) << "}";
    return set_scratch(os.str());
  }
}

EMSCRIPTEN_KEEPALIVE
const char *cavetto_hermes_wasm_call_global(int32_t handle, const char *fn_name, const char *arg_json) {
  WasmVmSlot *slot = get_slot(handle);
  if (!slot || !slot->runtime || !fn_name) {
    return set_scratch(R"({"ok":false,"failure_kind":"invalid_args","error":"invalid vm handle or fn_name"})");
  }
  double t0 = now_us();
  try {
    jsi::Runtime &rt = *slot->runtime;
    auto prop = rt.global().getProperty(rt, fn_name);
    if (!prop.isObject() || !prop.asObject(rt).isFunction(rt)) {
      std::ostringstream os;
      os << "{\"ok\":false,\"failure_kind\":\"missing_global\",\"error\":"
         << json_escape(std::string("missing global function: ") + fn_name) << "}";
      return set_scratch(os.str());
    }
    auto fn = prop.asObject(rt).asFunction(rt);
    jsi::Value ret = jsi::Value::undefined();
    if (arg_json && arg_json[0] != '\0') {
      auto json_obj = rt.global().getPropertyAsObject(rt, "JSON");
      auto parse_fn = json_obj.getPropertyAsFunction(rt, "parse");
      auto s = jsi::String::createFromUtf8(rt, arg_json);
      auto parsed = parse_fn.call(rt, jsi::Value(rt, std::move(s)));
      ret = fn.call(rt, parsed);
    } else {
      ret = fn.call(rt);
    }
    rt.drainMicrotasks();
    double eval_us = now_us() - t0;
    std::string out_str = ret.isUndefined() ? "undefined" : ret.toString(rt).utf8(rt);
    std::ostringstream os;
    os << "{\"ok\":true,\"eval_us\":" << eval_us << ",\"result\":" << json_escape(out_str) << "}";
    return set_scratch(os.str());
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    return set_scratch(R"({"ok":false,"failure_kind":"oom","error":"Hermes JSOutOfMemoryError"})");
  } catch (const jsi::JSError &err) {
    std::ostringstream os;
    os << "{\"ok\":false,\"failure_kind\":\"js_error\",\"error\":" << json_escape(err.getMessage()) << "}";
    return set_scratch(os.str());
  } catch (const std::exception &err) {
    std::ostringstream os;
    os << "{\"ok\":false,\"failure_kind\":\"cpp_exception\",\"error\":" << json_escape(err.what()) << "}";
    return set_scratch(os.str());
  }
}

EMSCRIPTEN_KEEPALIVE
const char *cavetto_hermes_wasm_dispatch_events(int32_t handle, const char *events_json) {
  WasmVmSlot *slot = get_slot(handle);
  if (!slot || !slot->runtime || !events_json) {
    return set_scratch(R"({"ok":false,"error":"invalid dispatch args"})");
  }
  double t0 = now_us();
  try {
    jsi::Runtime &rt = *slot->runtime;
    auto disp = rt.global().getProperty(rt, "__cavettoDispatchEvent");
    if (disp.isObject() && disp.asObject(rt).isFunction(rt)) {
      auto json_obj = rt.global().getPropertyAsObject(rt, "JSON");
      auto parse_fn = json_obj.getPropertyAsFunction(rt, "parse");
      auto parsed = parse_fn.call(rt, jsi::String::createFromUtf8(rt, events_json));
      disp.asObject(rt).asFunction(rt).call(rt, parsed);
      rt.drainMicrotasks();
    }
    auto tick = rt.global().getProperty(rt, "__cavettoTick");
    if (tick.isObject() && tick.asObject(rt).isFunction(rt)) {
      tick.asObject(rt).asFunction(rt).call(rt);
      rt.drainMicrotasks();
    }
    double eval_us = now_us() - t0;
    std::ostringstream os;
    os << "{\"ok\":true,\"eval_us\":" << eval_us << "}";
    return set_scratch(os.str());
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    return set_scratch(R"({"ok":false,"failure_kind":"oom","error":"Hermes JSOutOfMemoryError"})");
  } catch (const jsi::JSError &err) {
    std::ostringstream os;
    os << "{\"ok\":false,\"failure_kind\":\"js_error\",\"error\":" << json_escape(err.getMessage()) << "}";
    return set_scratch(os.str());
  } catch (const std::exception &err) {
    std::ostringstream os;
    os << "{\"ok\":false,\"failure_kind\":\"cpp_exception\",\"error\":" << json_escape(err.what()) << "}";
    return set_scratch(os.str());
  }
}

EMSCRIPTEN_KEEPALIVE
const char *cavetto_hermes_wasm_call_step(int32_t handle, const char *case_name, double seq) {
  WasmVmSlot *slot = get_slot(handle);
  if (!slot || !slot->runtime || !case_name) {
    return set_scratch(R"({"ok":false,"failure_kind":"invalid_args","error":"invalid args"})");
  }
  double t0 = now_us();
  try {
    jsi::Runtime &rt = *slot->runtime;
    auto prop = rt.global().getProperty(rt, "__cavettoBenchStep");
    if (!prop.isObject() || !prop.asObject(rt).isFunction(rt)) {
      return set_scratch(R"({"ok":false,"failure_kind":"missing_global","error":"missing __cavettoBenchStep"})");
    }
    auto fn = prop.asObject(rt).asFunction(rt);
    auto cname = jsi::String::createFromUtf8(rt, case_name);
    jsi::Value ret = fn.call(rt, jsi::Value(rt, std::move(cname)), jsi::Value(seq));
    rt.drainMicrotasks();
    auto tick = rt.global().getProperty(rt, "__cavettoTick");
    if (tick.isObject() && tick.asObject(rt).isFunction(rt)) {
      tick.asObject(rt).asFunction(rt).call(rt);
      rt.drainMicrotasks();
    }
    double eval_us = now_us() - t0;
    int ops = ret.isNumber() ? static_cast<int>(ret.asNumber()) : 0;
    std::ostringstream os;
    os << "{\"ok\":true,\"eval_us\":" << eval_us << ",\"ops\":" << ops << "}";
    return set_scratch(os.str());
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    return set_scratch(R"({"ok":false,"failure_kind":"oom","error":"Hermes JSOutOfMemoryError"})");
  } catch (const jsi::JSError &err) {
    std::ostringstream os;
    os << "{\"ok\":false,\"failure_kind\":\"js_error\",\"error\":" << json_escape(err.getMessage()) << "}";
    return set_scratch(os.str());
  } catch (const std::exception &err) {
    std::ostringstream os;
    os << "{\"ok\":false,\"failure_kind\":\"cpp_exception\",\"error\":" << json_escape(err.what()) << "}";
    return set_scratch(os.str());
  }
}

EMSCRIPTEN_KEEPALIVE
const char *cavetto_hermes_wasm_fire_timer(int32_t handle, int32_t timer_id) {
  WasmVmSlot *slot = get_slot(handle);
  if (!slot || !slot->runtime) {
    return set_scratch(R"({"ok":false,"error":"invalid handle"})");
  }
  try {
    jsi::Runtime &rt = *slot->runtime;
    auto reg = rt.global().getProperty(rt, "__cavettoTimerCallbacks");
    if (reg.isObject()) {
      std::string key = std::to_string(timer_id);
      auto cb = reg.asObject(rt).getProperty(rt, key.c_str());
      reg.asObject(rt).setProperty(rt, key.c_str(), jsi::Value::undefined());
      if (cb.isObject() && cb.asObject(rt).isFunction(rt)) {
        cb.asObject(rt).asFunction(rt).call(rt);
        rt.drainMicrotasks();
      }
    }
    return set_scratch(R"({"ok":true})");
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    return set_scratch(R"({"ok":false,"failure_kind":"oom","error":"Hermes JSOutOfMemoryError"})");
  } catch (const jsi::JSError &err) {
    std::ostringstream os;
    os << "{\"ok\":false,\"failure_kind\":\"js_error\",\"error\":" << json_escape(err.getMessage()) << "}";
    return set_scratch(os.str());
  }
}

EMSCRIPTEN_KEEPALIVE
const char *cavetto_hermes_wasm_fire_raf(int32_t handle, int32_t raf_id, double ts_ms) {
  WasmVmSlot *slot = get_slot(handle);
  if (!slot || !slot->runtime) {
    return set_scratch(R"({"ok":false,"error":"invalid handle"})");
  }
  double t0 = now_us();
  try {
    jsi::Runtime &rt = *slot->runtime;
    auto reg = rt.global().getProperty(rt, "__cavettoRafCallbacks");
    if (reg.isObject()) {
      std::string key = std::to_string(raf_id);
      auto cb = reg.asObject(rt).getProperty(rt, key.c_str());
      reg.asObject(rt).setProperty(rt, key.c_str(), jsi::Value::undefined());
      if (cb.isObject() && cb.asObject(rt).isFunction(rt)) {
        cb.asObject(rt).asFunction(rt).call(rt, jsi::Value(ts_ms));
        rt.drainMicrotasks();
      }
    }
    double eval_us = now_us() - t0;
    std::ostringstream os;
    os << "{\"ok\":true,\"eval_us\":" << eval_us << "}";
    return set_scratch(os.str());
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    return set_scratch(R"({"ok":false,"failure_kind":"oom","error":"Hermes JSOutOfMemoryError"})");
  } catch (const jsi::JSError &err) {
    std::ostringstream os;
    os << "{\"ok\":false,\"failure_kind\":\"js_error\",\"error\":" << json_escape(err.getMessage()) << "}";
    return set_scratch(os.str());
  }
}

EMSCRIPTEN_KEEPALIVE
const char *cavetto_hermes_wasm_heap_stats(int32_t handle) {
  WasmVmSlot *slot = get_slot(handle);
  if (!slot || !slot->runtime) {
    return set_scratch(R"({"ok":false,"error":"invalid handle"})");
  }
  return set_scratch(heap_info_json(*slot->runtime));
}

EMSCRIPTEN_KEEPALIVE
const char *cavetto_hermes_wasm_collect_garbage(int32_t handle) {
  WasmVmSlot *slot = get_slot(handle);
  if (!slot || !slot->runtime) {
    return set_scratch(R"({"ok":false,"error":"invalid handle"})");
  }
  double t0 = now_us();
  slot->runtime->instrumentation().collectGarbage("cavetto_bench");
  double gc_us = now_us() - t0;
  std::ostringstream os;
  os << "{\"ok\":true,\"gc_pause_us\":" << gc_us << ",\"heap\":" << heap_info_json(*slot->runtime) << "}";
  return set_scratch(os.str());
}

EMSCRIPTEN_KEEPALIVE
int32_t cavetto_hermes_wasm_debugger_is_supported() {
#ifdef HERMES_ENABLE_DEBUGGER
  return 1;
#else
  return 0;
#endif
}

EMSCRIPTEN_KEEPALIVE
void cavetto_hermes_wasm_debugger_set_mode(int32_t handle, int32_t hold_on_pause) {
#ifdef HERMES_ENABLE_DEBUGGER
  if (WasmVmSlot *slot = get_slot(handle)) {
    if (slot->debug_observer) slot->debug_observer->set_hold_on_pause(hold_on_pause != 0);
  }
#else
  (void)handle; (void)hold_on_pause;
#endif
}

EMSCRIPTEN_KEEPALIVE
int32_t cavetto_hermes_wasm_debugger_is_paused(int32_t handle) {
#ifdef HERMES_ENABLE_DEBUGGER
  if (WasmVmSlot *slot = get_slot(handle)) {
    if (slot->debug_observer) return slot->debug_observer->is_paused() ? 1 : 0;
  }
#else
  (void)handle;
#endif
  return 0;
}

EMSCRIPTEN_KEEPALIVE
const char *cavetto_hermes_wasm_debugger_take_last_pause(int32_t handle) {
#ifdef HERMES_ENABLE_DEBUGGER
  if (WasmVmSlot *slot = get_slot(handle)) {
    if (slot->debug_observer) return set_scratch(slot->debug_observer->last_pause_json());
  }
#else
  (void)handle;
#endif
  return set_scratch("");
}

EMSCRIPTEN_KEEPALIVE
int32_t cavetto_hermes_wasm_debugger_trigger_async_pause(int32_t handle) {
#ifdef HERMES_ENABLE_DEBUGGER
  if (WasmVmSlot *slot = get_slot(handle)) {
    if (slot->runtime) {
      slot->runtime->getDebugger().triggerAsyncPause(
          facebook::hermes::debugger::AsyncPauseKind::Explicit);
      return 0;
    }
  }
#else
  (void)handle;
#endif
  return 1;
}

EMSCRIPTEN_KEEPALIVE
const char *cavetto_hermes_wasm_debugger_set_breakpoint(int32_t handle, const char *file, uint32_t line) {
#ifdef HERMES_ENABLE_DEBUGGER
  WasmVmSlot *slot = get_slot(handle);
  if (!slot || !slot->runtime || !file) {
    return set_scratch(R"({"ok":false,"error":"invalid breakpoint args"})");
  }
  facebook::hermes::debugger::SourceLocation loc;
  loc.fileName = file;
  loc.line = line;
  loc.column = 1;
  auto bp_id = slot->runtime->getDebugger().setBreakpoint(loc);
  if (bp_id == facebook::hermes::debugger::kInvalidBreakpoint) {
    return set_scratch(R"({"ok":false,"error":"kInvalidBreakpoint"})");
  }
  std::ostringstream os;
  os << "{\"ok\":true,\"breakpointId\":" << bp_id << "}";
  return set_scratch(os.str());
#else
  (void)handle; (void)file; (void)line;
  return set_scratch(R"({"ok":false,"error":"Hermes debugger disabled"})");
#endif
}

EMSCRIPTEN_KEEPALIVE
const char *cavetto_hermes_wasm_debugger_resume(int32_t handle, const char *action) {
  (void)handle; (void)action;
  // In single-thread Worker mode, resumption is unblocked directly via Atomics.notify from Main Thread.
  return set_scratch(R"({"ok":true,"transport":"atomics_notify"})");
}

} // extern "C"
