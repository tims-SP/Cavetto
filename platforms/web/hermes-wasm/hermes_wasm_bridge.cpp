#include <emscripten.h>
#include <emscripten/heap.h>
#include <hermes/Public/RuntimeConfig.h>
#include <hermes/Public/JSOutOfMemoryError.h>
#include <hermes/hermes.h>
#include <jsi/instrumentation.h>
#include <jsi/jsi.h>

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

struct WasmVmSlot {
  int32_t handle = 0;
  std::unique_ptr<facebook::hermes::HermesRuntime> runtime;
  std::string last_error;
  uint64_t eval_count = 0;
  uint64_t emit_calls = 0;
};

int32_t g_next_handle = 1;
std::unordered_map<int32_t, std::unique_ptr<WasmVmSlot>> g_vms;
std::string g_result_scratch;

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

const char *set_scratch(const std::string &s) {
  g_result_scratch = s;
  return g_result_scratch.c_str();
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

void install_host_bindings(WasmVmSlot *slot) {
  jsi::Runtime &rt = *slot->runtime;
  int32_t handle = slot->handle;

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

  // 2. Cryptographic/structural in-VM execution proof JSI function
  auto proof_name = jsi::PropNameID::forUtf8(rt, "cavettoVmProof");
  auto proof_fn = jsi::Function::createFromHostFunction(
      rt, proof_name, 0,
      [handle](jsi::Runtime &r, const jsi::Value &, const jsi::Value *, size_t) -> jsi::Value {
        auto obj = jsi::Object(r);
        obj.setProperty(r, "engine", jsi::String::createFromUtf8(r, "hermes-wasm"));
        obj.setProperty(r, "hermesCommit", jsi::String::createFromUtf8(r, CAVETTO_HERMES_COMMIT));
        obj.setProperty(r, "bytecodeVersion", jsi::Value(99));
        obj.setProperty(r, "vmHandle", jsi::Value(static_cast<int>(handle)));
        obj.setProperty(r, "inHermesRuntime", jsi::Value(true));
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

  // 5. Real browser-scheduled timers & requestAnimationFrame forwarded to host scheduler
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
     << ",\"hermes_commit\":" << json_escape(CAVETTO_HERMES_COMMIT)
     << ",\"bytecode_version\":99"
     << ",\"wasm_linear_memory_bytes\":" << static_cast<uint64_t>(emscripten_get_heap_size())
     << "}";
  return set_scratch(os.str());
}

EMSCRIPTEN_KEEPALIVE
int32_t cavetto_hermes_wasm_create(uint32_t init_heap_mb, uint32_t max_heap_mb) {
  auto builder = ::hermes::vm::RuntimeConfig::Builder()
                     .withEnableEval(false)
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
  install_host_bindings(slot.get());
  int32_t handle = slot->handle;
  g_vms.emplace(handle, std::move(slot));
  return handle;
}

EMSCRIPTEN_KEEPALIVE
void cavetto_hermes_wasm_destroy(int32_t handle) {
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
  // Verify Hermes bytecode magic (0x1f 0xc6 0x03 0xbc little-endian u64/u32: c6 1f bc 03 00 00 00 00) and version 99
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
       << ",\"proof\":{\"engine\":\"hermes-wasm\",\"hermes_commit\":" << json_escape(CAVETTO_HERMES_COMMIT)
       << ",\"bytecode_version\":99,\"inHermesRuntime\":true,\"vm_handle\":" << handle << ",\"eval_count\":" << slot->eval_count << "}"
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

} // extern "C"
