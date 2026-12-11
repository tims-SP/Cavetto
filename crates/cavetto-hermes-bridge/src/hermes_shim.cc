#include "cavetto_hermes_common.hpp"
#include <hermes/hermes.h>
#include <hermes/Public/JSOutOfMemoryError.h>
#include <hermes/Public/RuntimeConfig.h>
#include <jsi/instrumentation.h>
#include <jsi/jsi.h>

#ifdef HERMES_ENABLE_DEBUGGER
#include <hermes/DebuggerAPI.h>
#endif

#include <algorithm>
#include <chrono>
#include <condition_variable>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <mutex>
#include <sstream>
#include <string>
#include <thread>
#include <unordered_map>
#include <utility>
#include <vector>

using namespace facebook;

namespace {
using MutationCallback = int (*)(void *, const uint8_t *, size_t);
using cavetto_hermes::OwnedBytes;

char *copy_string(const std::string &value) {
  auto *result = static_cast<char *>(std::malloc(value.size() + 1));
  if (result == nullptr) return nullptr;
  std::memcpy(result, value.data(), value.size());
  result[value.size()] = '\0';
  return result;
}

void set_error(char **out, const std::string &message) {
  if (out != nullptr) *out = copy_string(message);
}

#ifdef HERMES_ENABLE_DEBUGGER
using cavetto_hermes::json_escape;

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
      if (obj.isFunction(rt)) {
        return R"({"kind":"function"})";
      }
      if (obj.isArray(rt)) {
        return R"({"kind":"array"})";
      }
      return R"({"kind":"object"})";
    } catch (...) {
      return R"({"kind":"object"})";
    }
  }
  return R"({"kind":"unknown"})";
}

class GpuiDebugObserver final : public facebook::hermes::debugger::EventObserver {
 public:
  explicit GpuiDebugObserver(facebook::hermes::HermesRuntime *rt) : runtime_(rt) {}

  facebook::hermes::debugger::Command didPause(
      facebook::hermes::debugger::Debugger &debugger) override {
    const auto &state = debugger.getProgramState();
    std::string snapshot = serialize_state(state);

    std::unique_lock<std::mutex> lk(mu_);
    last_pause_json_ = snapshot;
    if (eval_pending_ &&
        state.getPauseReason() == facebook::hermes::debugger::PauseReason::EvalComplete) {
      const auto &er = state.getEvalResult();
      std::ostringstream eos;
      eos << "{\"ok\":" << (er.isException ? "false" : "true");
      if (er.isException) {
        eos << ",\"error\":" << json_escape(er.exceptionDetails.text);
      } else {
        eos << ",\"value\":" << jsi_value_to_json(*runtime_, er.value);
      }
      eos << ",\"snapshot\":" << snapshot << "}";
      eval_result_json_ = eos.str();
      eval_pending_ = false;
      eval_cv_.notify_all();
    }
    if (!hold_on_pause_) {
      return facebook::hermes::debugger::Command::continueExecution();
    }
    paused_ = true;
    pending_action_.clear();
    cv_.wait(lk, [&] { return !pending_action_.empty() || shutdown_; });
    paused_ = false;
    if (shutdown_ || pending_action_ == "continue") {
      return facebook::hermes::debugger::Command::continueExecution();
    }
    if (pending_action_ == "__eval__") {
      eval_pending_ = true;
      return facebook::hermes::debugger::Command::eval(pending_eval_expr_, pending_eval_frame_);
    }
    if (pending_action_ == "step_over") {
      return facebook::hermes::debugger::Command::step(
          facebook::hermes::debugger::StepMode::Over);
    }
    if (pending_action_ == "step_into") {
      return facebook::hermes::debugger::Command::step(
          facebook::hermes::debugger::StepMode::Into);
    }
    if (pending_action_ == "step_out") {
      return facebook::hermes::debugger::Command::step(
          facebook::hermes::debugger::StepMode::Out);
    }
    return facebook::hermes::debugger::Command::continueExecution();
  }

  void set_hold_on_pause(bool hold) {
    std::lock_guard<std::mutex> lk(mu_);
    hold_on_pause_ = hold;
  }

  bool is_paused() {
    std::lock_guard<std::mutex> lk(mu_);
    return paused_;
  }

  std::string take_last_pause() {
    std::lock_guard<std::mutex> lk(mu_);
    return last_pause_json_;
  }

  bool resume_with(const std::string &action) {
    std::lock_guard<std::mutex> lk(mu_);
    if (!paused_) return false;
    pending_action_ = action;
    cv_.notify_all();
    return true;
  }

  bool eval_in_frame(uint32_t frame_index, const std::string &expr, std::string &out_json,
                     std::string &out_err) {
    std::unique_lock<std::mutex> lk(mu_);
    if (!paused_) {
      out_err = "runtime is not currently paused";
      return false;
    }
    if (eval_pending_) {
      out_err = "another paused-frame evaluation is already in progress";
      return false;
    }
    pending_eval_frame_ = frame_index;
    pending_eval_expr_ = expr;
    eval_result_json_.clear();
    pending_action_ = "__eval__";
    cv_.notify_all();
    const bool completed = eval_cv_.wait_for(
        lk, std::chrono::seconds(5), [&] { return (!eval_pending_ && !eval_result_json_.empty()) || shutdown_; });
    if (!completed || shutdown_) {
      eval_pending_ = false;
      out_err = "paused-frame evaluation timed out or aborted";
      return false;
    }
    out_json = eval_result_json_;
    return true;
  }

  void shutdown() {
    std::lock_guard<std::mutex> lk(mu_);
    shutdown_ = true;
    cv_.notify_all();
    eval_cv_.notify_all();
  }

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

  facebook::hermes::HermesRuntime *runtime_;
  std::mutex mu_;
  std::condition_variable cv_;
  std::condition_variable eval_cv_;
  bool hold_on_pause_ = false;
  bool paused_ = false;
  bool shutdown_ = false;
  bool eval_pending_ = false;
  uint32_t pending_eval_frame_ = 0;
  std::string pending_eval_expr_;
  std::string eval_result_json_;
  std::string pending_action_;
  std::string last_pause_json_;
};
#endif

struct PendingTimer {
  uint64_t id = 0;
  uint64_t seq = 0;
  std::chrono::steady_clock::time_point due;
  double interval_ms = 0.0;
  bool repeat = false;
  bool cancelled = false;
  std::shared_ptr<jsi::Function> cb;
  std::vector<std::shared_ptr<jsi::Value>> args;
};

struct RuntimeHandle {
  std::unique_ptr<facebook::hermes::HermesRuntime> runtime;
#ifdef HERMES_ENABLE_DEBUGGER
  std::unique_ptr<GpuiDebugObserver> debug_observer;
#endif
  std::unordered_map<uint64_t, PendingTimer> timers;
  uint64_t next_timer_id = 1;
  uint64_t next_timer_seq = 1;
};

uint64_t schedule_timer_entry(
    RuntimeHandle *handle,
    jsi::Runtime &rt,
    const jsi::Value *args,
    size_t count,
    bool repeat) {
  if (!handle || count < 1 || !args[0].isObject() || !args[0].asObject(rt).isFunction(rt)) {
    return 0;
  }
  double delay_ms = 0.0;
  if (count >= 2 && args[1].isNumber()) {
    delay_ms = args[1].asNumber();
    if (!(delay_ms >= 0.0)) delay_ms = 0.0;
  }
  PendingTimer entry;
  entry.id = handle->next_timer_id++;
  entry.seq = handle->next_timer_seq++;
  auto delay_us = static_cast<int64_t>(delay_ms * 1000.0);
  entry.due = std::chrono::steady_clock::now() + std::chrono::microseconds(delay_us);
  entry.interval_ms = delay_ms;
  entry.repeat = repeat;
  entry.cancelled = false;
  entry.cb = std::make_shared<jsi::Function>(args[0].asObject(rt).asFunction(rt));
  for (size_t i = 2; i < count; ++i) {
    entry.args.push_back(std::make_shared<jsi::Value>(rt, args[i]));
  }
  const uint64_t tid = entry.id;
  handle->timers.emplace(tid, std::move(entry));
  return tid;
}

void cancel_timer_entry(RuntimeHandle *handle, const jsi::Value *args, size_t count) {
  if (!handle || count < 1 || !args[0].isNumber()) return;
  const double raw = args[0].asNumber();
  if (!(raw > 0.0)) return;
  const uint64_t tid = static_cast<uint64_t>(raw);
  auto it = handle->timers.find(tid);
  if (it != handle->timers.end()) {
    it->second.cancelled = true;
    handle->timers.erase(it);
  }
}

void install_base_runtime_shims(RuntimeHandle *handle, jsi::Runtime &runtime) {
  if (runtime.global().getProperty(runtime, "console").isUndefined()) {
    auto console_obj = jsi::Object(runtime);
    for (const char *m : {"log", "info", "warn", "error", "debug"}) {
      bool is_err = (std::strcmp(m, "error") == 0 || std::strcmp(m, "warn") == 0);
      auto mid = jsi::PropNameID::forUtf8(runtime, std::string(m));
      auto mfn = jsi::Function::createFromHostFunction(
          runtime, mid, 0,
          [is_err, m](jsi::Runtime &rt, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
            if (is_err) {
              std::fprintf(stderr, "[hermes:%s]", m);
              for (size_t i = 0; i < count; ++i) {
                try {
                  std::fprintf(stderr, " %s", args[i].toString(rt).utf8(rt).c_str());
                } catch (...) {
                  std::fprintf(stderr, " [unprintable]");
                }
              }
              std::fprintf(stderr, "\n");
            }
            return jsi::Value::undefined();
          });
      console_obj.setProperty(runtime, mid, std::move(mfn));
    }
    runtime.global().setProperty(runtime, "console", std::move(console_obj));
  }
  if (runtime.global().getProperty(runtime, "setTimeout").isUndefined()) {
    auto st_name = jsi::PropNameID::forUtf8(runtime, std::string("setTimeout"));
    auto st_fn = jsi::Function::createFromHostFunction(
        runtime, st_name, 1,
        [handle](jsi::Runtime &rt, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
          const uint64_t tid = schedule_timer_entry(handle, rt, args, count, false);
          return jsi::Value(static_cast<double>(tid));
        });
    runtime.global().setProperty(runtime, st_name, std::move(st_fn));
    auto ct_name = jsi::PropNameID::forUtf8(runtime, std::string("clearTimeout"));
    auto ct_fn = jsi::Function::createFromHostFunction(
        runtime, ct_name, 1,
        [handle](jsi::Runtime &, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
          cancel_timer_entry(handle, args, count);
          return jsi::Value::undefined();
        });
    runtime.global().setProperty(runtime, ct_name, std::move(ct_fn));
  }
  if (runtime.global().getProperty(runtime, "setInterval").isUndefined()) {
    auto si_name = jsi::PropNameID::forUtf8(runtime, std::string("setInterval"));
    auto si_fn = jsi::Function::createFromHostFunction(
        runtime, si_name, 1,
        [handle](jsi::Runtime &rt, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
          const uint64_t tid = schedule_timer_entry(handle, rt, args, count, true);
          return jsi::Value(static_cast<double>(tid));
        });
    runtime.global().setProperty(runtime, si_name, std::move(si_fn));
    auto ci_name = jsi::PropNameID::forUtf8(runtime, std::string("clearInterval"));
    auto ci_fn = jsi::Function::createFromHostFunction(
        runtime, ci_name, 1,
        [handle](jsi::Runtime &, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
          cancel_timer_entry(handle, args, count);
          return jsi::Value::undefined();
        });
    runtime.global().setProperty(runtime, ci_name, std::move(ci_fn));
  }
  if (runtime.global().getProperty(runtime, "queueMicrotask").isUndefined()) {
    auto qm_name = jsi::PropNameID::forUtf8(runtime, std::string("queueMicrotask"));
    auto qm_fn = jsi::Function::createFromHostFunction(
        runtime, qm_name, 1,
        [](jsi::Runtime &rt, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
          if (count >= 1 && args[0].isObject() && args[0].asObject(rt).isFunction(rt)) {
            auto promise_ctor = rt.global().getPropertyAsObject(rt, "Promise");
            auto resolve = promise_ctor.getPropertyAsFunction(rt, "resolve");
            auto p = resolve.callWithThis(rt, promise_ctor).asObject(rt);
            auto then_fn = p.getPropertyAsFunction(rt, "then");
            then_fn.callWithThis(rt, p, args[0]);
          }
          return jsi::Value::undefined();
        });
    runtime.global().setProperty(runtime, qm_name, std::move(qm_fn));
  }
  if (runtime.global().getProperty(runtime, "performance").isUndefined()) {
    static const auto kPerfOrigin = std::chrono::steady_clock::now();
    auto perf = jsi::Object(runtime);
    auto now_name = jsi::PropNameID::forUtf8(runtime, std::string("now"));
    auto now_fn = jsi::Function::createFromHostFunction(
        runtime, now_name, 0,
        [](jsi::Runtime &, const jsi::Value &, const jsi::Value *, size_t) -> jsi::Value {
          auto us = std::chrono::duration_cast<std::chrono::nanoseconds>(
                        std::chrono::steady_clock::now() - kPerfOrigin)
                        .count();
          return jsi::Value(static_cast<double>(us) / 1e6);
        });
    perf.setProperty(runtime, now_name, std::move(now_fn));
    runtime.global().setProperty(runtime, "performance", std::move(perf));
  }
  cavetto_hermes::install_shared_vm_proof(runtime, "native-hermes", true);
}

} // namespace

extern "C" {

void *cavetto_hermes_create_with_config(uint32_t init_heap_mb, uint32_t max_heap_mb, int enable_eval) {
  auto runtime = facebook::hermes::makeHermesRuntimeNoThrow(
      cavetto_hermes::build_runtime_config(init_heap_mb, max_heap_mb, enable_eval != 0));
  if (!runtime) return nullptr;
  auto *handle = new RuntimeHandle();
  handle->runtime = std::move(runtime);
#ifdef HERMES_ENABLE_DEBUGGER
  handle->debug_observer = std::make_unique<GpuiDebugObserver>(handle->runtime.get());
  handle->runtime->getDebugger().setIsDebuggerAttached(true);
  handle->runtime->getDebugger().setEventObserver(handle->debug_observer.get());
#endif
  return handle;
}

void cavetto_hermes_destroy(void *raw) {
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (!handle) return;
  // Release all JSI Function/Value handles before tearing down HermesRuntime.
  handle->timers.clear();
#ifdef HERMES_ENABLE_DEBUGGER
  if (handle->debug_observer) {
    handle->debug_observer->shutdown();
    if (handle->runtime) {
      handle->runtime->getDebugger().setEventObserver(nullptr);
    }
  }
#endif
  handle->runtime.reset();
  delete handle;
}

int cavetto_hermes_install_runtime_shims(void *raw, char **out_error) {
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (handle == nullptr || handle->runtime == nullptr) {
    set_error(out_error, "invalid Hermes runtime shim arguments");
    return 1;
  }
  try {
    install_base_runtime_shims(handle, *handle->runtime);
    return 0;
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    set_error(out_error, "Hermes out of memory while installing runtime shims");
    return 2;
  } catch (const std::exception &error) {
    set_error(out_error, error.what());
    return 1;
  }
}

int cavetto_hermes_install_mutation_sink(void *raw, MutationCallback callback,
                                      void *user_data, char **out_error) {
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (handle == nullptr || handle->runtime == nullptr || callback == nullptr) {
    set_error(out_error, "invalid Hermes mutation sink arguments");
    return 1;
  }
  try {
    jsi::Runtime &runtime = *handle->runtime;

    // 1. Standard JSON JSI batch sink (preserves G1-G5 compatibility)
    auto name = jsi::PropNameID::forUtf8(runtime, std::string("cavettoEmit"));
    auto function = jsi::Function::createFromHostFunction(
        runtime, name, 1,
        [callback, user_data](jsi::Runtime &rt, const jsi::Value &,
                              const jsi::Value *args, size_t count) -> jsi::Value {
          if (count != 1 || !args[0].isString()) {
            throw jsi::JSError(rt, "cavettoEmit expects one JSON string");
          }
          const std::string payload = args[0].asString(rt).utf8(rt);
          const int status = callback(
              user_data, reinterpret_cast<const uint8_t *>(payload.data()),
              payload.size());
          if (status != 0) {
            throw jsi::JSError(rt, "Rust GPUI mutation sink rejected the batch");
          }
          return jsi::Value::undefined();
        });
    runtime.global().setProperty(runtime, name, std::move(function));

    // 2. Dual JSI ArrayBuffer binary channel (avoids UTF-16 <-> UTF-8 JS stringify copy on binary ops)
    auto bin_name = jsi::PropNameID::forUtf8(runtime, std::string("cavettoEmitBinary"));
    auto bin_fn = jsi::Function::createFromHostFunction(
        runtime, bin_name, 1,
        [callback, user_data](jsi::Runtime &rt, const jsi::Value &,
                              const jsi::Value *args, size_t count) -> jsi::Value {
          if (count != 1 || !args[0].isObject()) {
            throw jsi::JSError(rt, "cavettoEmitBinary expects one ArrayBuffer");
          }
          auto obj = args[0].asObject(rt);
          if (!obj.isArrayBuffer(rt)) {
            throw jsi::JSError(rt, "cavettoEmitBinary argument must be ArrayBuffer");
          }
          auto ab = obj.getArrayBuffer(rt);
          const int status = callback(user_data, ab.data(rt), ab.size(rt));
          if (status != 0) {
            throw jsi::JSError(rt, "Rust GPUI binary sink rejected the batch");
          }
          return jsi::Value::undefined();
        });
    runtime.global().setProperty(runtime, bin_name, std::move(bin_fn));

    // 3. UI frame scheduling shim + shared base runtime shims
    if (runtime.global().getProperty(runtime, "requestAnimationFrame").isUndefined()) {
      auto raf_name = jsi::PropNameID::forUtf8(runtime, std::string("requestAnimationFrame"));
      auto raf_fn = jsi::Function::createFromHostFunction(
          runtime, raf_name, 1,
          [](jsi::Runtime &rt, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
            if (count >= 1 && args[0].isObject() && args[0].asObject(rt).isFunction(rt)) {
              auto promise_ctor = rt.global().getPropertyAsObject(rt, "Promise");
              auto resolve = promise_ctor.getPropertyAsFunction(rt, "resolve");
              auto p = resolve.callWithThis(rt, promise_ctor).asObject(rt);
              auto then_fn = p.getPropertyAsFunction(rt, "then");
              then_fn.callWithThis(rt, p, args[0]);
            }
            return jsi::Value(1);
          });
      runtime.global().setProperty(runtime, raf_name, std::move(raf_fn));
    }
    install_base_runtime_shims(handle, runtime);

    return 0;
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    set_error(out_error, "Hermes out of memory while installing cavettoEmit");
    return 2;
  } catch (const std::exception &error) {
    set_error(out_error, error.what());
    return 1;
  }
}

int cavetto_hermes_install_inspector_bridge(void *raw, MutationCallback callback,
                                         void *user_data, char **out_error) {
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (handle == nullptr || handle->runtime == nullptr || callback == nullptr) {
    set_error(out_error, "invalid inspector bridge args");
    return 1;
  }
  try {
    jsi::Runtime &runtime = *handle->runtime;
    auto name = jsi::PropNameID::forUtf8(runtime, std::string("__cavettoInspectorPublish"));
    auto fn = jsi::Function::createFromHostFunction(
        runtime, name, 2,
        [callback, user_data](jsi::Runtime &rt, const jsi::Value &,
                              const jsi::Value *args, size_t count) -> jsi::Value {
          if (count < 2 || !args[0].isString()) return jsi::Value::undefined();
          auto json_obj = rt.global().getPropertyAsObject(rt, "JSON");
          auto stringify = json_obj.getPropertyAsFunction(rt, "stringify");
          auto obj = jsi::Object(rt);
          obj.setProperty(rt, "module", args[0]);
          obj.setProperty(rt, "value", args[1]);
          auto str_val = stringify.call(rt, jsi::Value(rt, std::move(obj)));
          if (str_val.isString()) {
            const std::string payload = str_val.asString(rt).utf8(rt);
            callback(user_data, reinterpret_cast<const uint8_t *>(payload.data()), payload.size());
          }
          return jsi::Value::undefined();
        });
    runtime.global().setProperty(runtime, name, std::move(fn));
    return 0;
  } catch (const std::exception &error) {
    set_error(out_error, error.what());
    return 1;
  }
}

int cavetto_hermes_eval_hbc(void *raw, const uint8_t *data, size_t length,
                         char **out_value, char **out_error) {
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (handle == nullptr || handle->runtime == nullptr || data == nullptr || length == 0) {
    set_error(out_error, "invalid Hermes HBC evaluation arguments");
    return 1;
  }
  uint32_t hbc_ver = 0;
  std::string hbc_err;
  if (!cavetto_hermes::validate_hbc_v99(data, length, &hbc_ver, &hbc_err)) {
    set_error(out_error, hbc_err + " (got bytecode version " + std::to_string(hbc_ver) + ")");
    return 1;
  }
  try {
    auto buffer = std::make_shared<OwnedBytes>(std::vector<uint8_t>(data, data + length));
    jsi::Value value = handle->runtime->evaluateJavaScript(buffer, "<cavetto-hbc>");
    handle->runtime->drainMicrotasks();
    const std::string result = value.isUndefined()
        ? std::string("undefined")
        : value.toString(*handle->runtime).utf8(*handle->runtime);
    if (out_value != nullptr) *out_value = copy_string(result);
    return 0;
  } catch (const jsi::JSError &error) {
    set_error(out_error, error.getMessage());
    return 1;
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    set_error(out_error, "Hermes out of memory while evaluating HBC");
    return 2;
  } catch (const std::exception &error) {
    set_error(out_error, error.what());
    return 1;
  }
}

int cavetto_hermes_eval_source(void *raw, const uint8_t *data, size_t length,
                            const char *source_url,
                            char **out_value, char **out_error) {
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (handle == nullptr || handle->runtime == nullptr || data == nullptr || length == 0) {
    set_error(out_error, "invalid Hermes source evaluation arguments");
    return 1;
  }
  try {
    auto buffer = std::make_shared<OwnedBytes>(std::vector<uint8_t>(data, data + length));
    const std::string url = source_url ? std::string(source_url) : std::string("<cavetto-js>");
    jsi::Value value = handle->runtime->evaluateJavaScript(buffer, url);
    handle->runtime->drainMicrotasks();
    const std::string result = value.isUndefined()
        ? std::string("undefined")
        : value.toString(*handle->runtime).utf8(*handle->runtime);
    if (out_value != nullptr) *out_value = copy_string(result);
    return 0;
  } catch (const jsi::JSError &error) {
    set_error(out_error, error.getMessage());
    return 1;
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    set_error(out_error, "Hermes out of memory while evaluating source");
    return 2;
  } catch (const std::exception &error) {
    set_error(out_error, error.what());
    return 1;
  }
}

int cavetto_hermes_dispatch_event(void *raw, const uint8_t *json_bytes, size_t length,
                               char **out_error) {
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (handle == nullptr || handle->runtime == nullptr || json_bytes == nullptr) {
    set_error(out_error, "invalid dispatch_event args");
    return 1;
  }
  try {
    jsi::Runtime &rt = *handle->runtime;
    auto global = rt.global();
    auto dispatch_prop = global.getProperty(rt, "__cavettoDispatchEvent");
    if (!dispatch_prop.isObject() || !dispatch_prop.asObject(rt).isFunction(rt)) {
      set_error(out_error, "globalThis.__cavettoDispatchEvent is not registered");
      return 1;
    }
    auto json_obj = global.getPropertyAsObject(rt, "JSON");
    auto parse_fn = json_obj.getPropertyAsFunction(rt, "parse");
    auto json_str = jsi::String::createFromUtf8(rt, json_bytes, length);
    auto parsed = parse_fn.call(rt, jsi::Value(rt, std::move(json_str)));
    dispatch_prop.asObject(rt).asFunction(rt).call(rt, parsed);
    rt.drainMicrotasks();
    auto tick_prop = global.getProperty(rt, "__cavettoTick");
    if (tick_prop.isObject() && tick_prop.asObject(rt).isFunction(rt)) {
      tick_prop.asObject(rt).asFunction(rt).call(rt);
      rt.drainMicrotasks();
    }
    return 0;
  } catch (const jsi::JSError &error) {
    set_error(out_error, error.getMessage());
    return 1;
  } catch (const std::exception &error) {
    set_error(out_error, error.what());
    return 1;
  }
}

int cavetto_hermes_debugger_is_supported() {
#ifdef HERMES_ENABLE_DEBUGGER
  return 1;
#else
  return 0;
#endif
}

void cavetto_hermes_debugger_set_mode(void *raw, int hold_on_pause) {
#ifdef HERMES_ENABLE_DEBUGGER
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (handle && handle->debug_observer) {
    handle->debug_observer->set_hold_on_pause(hold_on_pause != 0);
  }
#else
  (void)raw;
  (void)hold_on_pause;
#endif
}

int cavetto_hermes_debugger_is_paused(void *raw) {
#ifdef HERMES_ENABLE_DEBUGGER
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (handle && handle->debug_observer) {
    return handle->debug_observer->is_paused() ? 1 : 0;
  }
  return 0;
#else
  (void)raw;
  return 0;
#endif
}

int cavetto_hermes_debugger_take_last_pause(void *raw, char **out_json) {
#ifdef HERMES_ENABLE_DEBUGGER
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (!handle || !handle->debug_observer || !out_json) return 1;
  std::string s = handle->debug_observer->take_last_pause();
  *out_json = copy_string(s);
  return s.empty() ? 1 : 0;
#else
  (void)raw;
  (void)out_json;
  return 1;
#endif
}

int cavetto_hermes_debugger_trigger_async_pause(void *raw) {
#ifdef HERMES_ENABLE_DEBUGGER
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (!handle || !handle->runtime) return 1;
  handle->runtime->getDebugger().triggerAsyncPause(
      facebook::hermes::debugger::AsyncPauseKind::Explicit);
  return 0;
#else
  (void)raw;
  return 1;
#endif
}

int cavetto_hermes_debugger_set_breakpoint(void *raw, const char *file, uint32_t line,
                                        uint64_t *out_id, char **out_err) {
#ifdef HERMES_ENABLE_DEBUGGER
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (!handle || !handle->runtime || !file) {
    set_error(out_err, "invalid breakpoint args");
    return 1;
  }
  facebook::hermes::debugger::SourceLocation loc;
  loc.fileName = file;
  loc.line = line;
  loc.column = 1;
  auto bp_id = handle->runtime->getDebugger().setBreakpoint(loc);
  if (out_id) *out_id = bp_id;
  return bp_id == facebook::hermes::debugger::kInvalidBreakpoint ? 1 : 0;
#else
  (void)raw; (void)file; (void)line; (void)out_id;
  set_error(out_err, "Hermes debugger disabled in this build profile");
  return 1;
#endif
}

int cavetto_hermes_debugger_resume(void *raw, const char *action, char **out_err) {
#ifdef HERMES_ENABLE_DEBUGGER
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (!handle || !handle->debug_observer || !action) {
    set_error(out_err, "invalid debugger resume args");
    return 1;
  }
  if (!handle->debug_observer->resume_with(action)) {
    set_error(out_err, "runtime is not currently paused");
    return 1;
  }
  return 0;
#else
  (void)raw; (void)action;
  set_error(out_err, "Hermes debugger disabled in this build profile");
  return 1;
#endif
}

int cavetto_hermes_debugger_eval_in_frame(void *raw, uint32_t frame_index, const char *expr,
                                          char **out_json, char **out_err) {
#ifdef HERMES_ENABLE_DEBUGGER
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (!handle || !handle->debug_observer || !expr || !out_json) {
    set_error(out_err, "invalid debugger eval_in_frame args");
    return 1;
  }
  std::string res_json;
  std::string err;
  if (!handle->debug_observer->eval_in_frame(frame_index, expr, res_json, err)) {
    set_error(out_err, err);
    return 1;
  }
  *out_json = copy_string(res_json);
  return 0;
#else
  (void)raw; (void)frame_index; (void)expr; (void)out_json;
  set_error(out_err, "Hermes debugger disabled in this build profile");
  return 1;
#endif
}

int cavetto_hermes_call_global(void *raw, const char *fn_name, const char *arg_json,
                               char **out_value, char **out_error) {
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (!handle || !handle->runtime || !fn_name) {
    set_error(out_error, "invalid call_global args");
    return 1;
  }
  try {
    jsi::Runtime &rt = *handle->runtime;
    auto prop = rt.global().getProperty(rt, fn_name);
    if (!prop.isObject() || !prop.asObject(rt).isFunction(rt)) {
      set_error(out_error, std::string("missing global function: ") + fn_name);
      return 1;
    }
    auto fn = prop.asObject(rt).asFunction(rt);
    jsi::Value ret = jsi::Value::undefined();
    if (arg_json && arg_json[0] != '\0') {
      auto json_obj = rt.global().getPropertyAsObject(rt, "JSON");
      auto parse_fn = json_obj.getPropertyAsFunction(rt, "parse");
      auto arg_str = jsi::String::createFromUtf8(rt, arg_json);
      auto parsed = parse_fn.call(rt, jsi::Value(rt, std::move(arg_str)));
      ret = fn.call(rt, parsed);
    } else {
      ret = fn.call(rt);
    }
    rt.drainMicrotasks();
    if (out_value != nullptr) {
      std::string out_str = ret.isUndefined() ? "undefined" : ret.toString(rt).utf8(rt);
      *out_value = copy_string(out_str);
    }
    return 0;
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    set_error(out_error, "Hermes out of memory during call_global");
    return 2;
  } catch (const jsi::JSError &error) {
    set_error(out_error, error.getMessage());
    return 1;
  } catch (const std::exception &error) {
    set_error(out_error, error.what());
    return 1;
  }
}

int cavetto_hermes_heap_stats(void *raw, char **out_json, char **out_error) {
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (!handle || !handle->runtime || !out_json) {
    set_error(out_error, "invalid heap_stats args");
    return 1;
  }
  try {
    auto info = handle->runtime->instrumentation().getHeapInfo(false);
    std::ostringstream os;
    os << "{";
    bool first = true;
    for (const auto &kv : info) {
      if (!first) os << ",";
      first = false;
      os << "\"" << kv.first << "\":" << kv.second;
    }
    os << "}";
    *out_json = copy_string(os.str());
    return 0;
  } catch (const std::exception &error) {
    set_error(out_error, error.what());
    return 1;
  }
}

int cavetto_hermes_collect_garbage(void *raw, char **out_json, char **out_error) {
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (!handle || !handle->runtime) {
    set_error(out_error, "invalid collect_garbage args");
    return 1;
  }
  try {
    auto t0 = std::chrono::steady_clock::now();
    handle->runtime->instrumentation().collectGarbage("cavetto_bench");
    auto us = std::chrono::duration_cast<std::chrono::microseconds>(
                  std::chrono::steady_clock::now() - t0)
                  .count();
    if (out_json) {
      auto info = handle->runtime->instrumentation().getHeapInfo(false);
      std::ostringstream os;
      os << "{\"gc_pause_us\":" << us << ",\"heap\":{";
      bool first = true;
      for (const auto &kv : info) {
        if (!first) os << ",";
        first = false;
        os << "\"" << kv.first << "\":" << kv.second;
      }
      os << "}}";
      *out_json = copy_string(os.str());
    }
    return 0;
  } catch (const std::exception &error) {
    set_error(out_error, error.what());
    return 1;
  }
}

size_t cavetto_hermes_pending_timers_count(void *raw) {
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (!handle) return 0;
  return handle->timers.size();
}

int cavetto_hermes_drain_timers(void *raw, uint64_t max_wait_ms, uint32_t *out_fired, char **out_error) {
  auto *handle = static_cast<RuntimeHandle *>(raw);
  if (handle == nullptr || handle->runtime == nullptr) {
    set_error(out_error, "invalid drain_timers args");
    return 1;
  }
  uint32_t fired = 0;
  try {
    jsi::Runtime &rt = *handle->runtime;
    rt.drainMicrotasks();
    const auto start = std::chrono::steady_clock::now();
    const auto deadline = start + std::chrono::milliseconds(max_wait_ms);

    while (!handle->timers.empty()) {
      const auto now = std::chrono::steady_clock::now();
      std::vector<uint64_t> due_ids;
      auto next_due = std::chrono::steady_clock::time_point::max();
      for (const auto &kv : handle->timers) {
        if (kv.second.cancelled) continue;
        if (kv.second.due <= now) {
          due_ids.push_back(kv.first);
        } else if (kv.second.due < next_due) {
          next_due = kv.second.due;
        }
      }
      if (due_ids.empty()) {
        if (max_wait_ms == 0 || now >= deadline || next_due == std::chrono::steady_clock::time_point::max()) {
          break;
        }
        const auto wake_at = next_due < deadline ? next_due : deadline;
        std::this_thread::sleep_until(wake_at);
        continue;
      }
      std::sort(due_ids.begin(), due_ids.end(), [handle](uint64_t a, uint64_t b) {
        const auto &ta = handle->timers.at(a);
        const auto &tb = handle->timers.at(b);
        if (ta.due != tb.due) return ta.due < tb.due;
        return ta.seq < tb.seq;
      });
      for (uint64_t tid : due_ids) {
        auto it = handle->timers.find(tid);
        if (it == handle->timers.end() || it->second.cancelled) {
          continue;
        }
        auto cb = it->second.cb;
        auto args_shared = it->second.args;
        const bool repeat = it->second.repeat;
        const double interval_ms = it->second.interval_ms;
        if (repeat) {
          const double clamped = interval_ms >= 1.0 ? interval_ms : 1.0;
          it->second.due = std::chrono::steady_clock::now() +
                           std::chrono::microseconds(static_cast<int64_t>(clamped * 1000.0));
        } else {
          handle->timers.erase(it);
        }
        std::vector<jsi::Value> call_args;
        call_args.reserve(args_shared.size());
        for (const auto &sp : args_shared) {
          call_args.emplace_back(rt, *sp);
        }
        if (call_args.empty()) {
          cb->call(rt);
        } else {
          cb->call(rt, static_cast<const jsi::Value *>(call_args.data()), call_args.size());
        }
        rt.drainMicrotasks();
        fired += 1;
      }
    }
    if (fired > 0) {
      auto tick_prop = rt.global().getProperty(rt, "__cavettoTick");
      if (tick_prop.isObject() && tick_prop.asObject(rt).isFunction(rt)) {
        tick_prop.asObject(rt).asFunction(rt).call(rt);
        rt.drainMicrotasks();
      }
    }
    if (out_fired != nullptr) *out_fired = fired;
    return 0;
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    if (out_fired != nullptr) *out_fired = fired;
    set_error(out_error, "Hermes out of memory while draining timers");
    return 2;
  } catch (const jsi::JSError &error) {
    if (out_fired != nullptr) *out_fired = fired;
    set_error(out_error, error.getMessage());
    return 1;
  } catch (const std::exception &error) {
    if (out_fired != nullptr) *out_fired = fired;
    set_error(out_error, error.what());
    return 1;
  }
}

void cavetto_hermes_free_string(char *value) { std::free(value); }

} // extern "C"
