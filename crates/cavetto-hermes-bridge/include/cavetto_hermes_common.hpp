#pragma once

#include <hermes/Public/RuntimeConfig.h>
#include <jsi/jsi.h>

#include <cstdint>
#include <cstdio>
#include <sstream>
#include <string>
#include <utility>
#include <vector>

namespace cavetto_hermes {

class OwnedBytes final : public ::facebook::jsi::Buffer {
 public:
  explicit OwnedBytes(std::vector<uint8_t> bytes) : bytes_(std::move(bytes)) {}
  size_t size() const override { return bytes_.size(); }
  const uint8_t *data() const override { return bytes_.data(); }

 private:
  std::vector<uint8_t> bytes_;
};

inline std::string json_escape(const std::string &s) {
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

inline ::hermes::vm::RuntimeConfig build_runtime_config(
    uint32_t init_heap_mb,
    uint32_t max_heap_mb,
    bool enable_eval) {
  auto builder = ::hermes::vm::RuntimeConfig::Builder()
                     .withEnableEval(enable_eval)
                     .withMicrotaskQueue(true)
                     .withAsyncBreakCheckInEval(true)
                     .withES6BlockScoping(true);
  if (init_heap_mb > 0 || max_heap_mb > 0) {
    auto gc_builder = ::hermes::vm::GCConfig::Builder();
    if (init_heap_mb > 0) {
      gc_builder.withInitHeapSize(
          static_cast<::hermes::vm::gcheapsize_t>(init_heap_mb) * 1024u * 1024u);
    }
    if (max_heap_mb > 0) {
      gc_builder.withMaxHeapSize(
          static_cast<::hermes::vm::gcheapsize_t>(max_heap_mb) * 1024u * 1024u);
    }
    builder.withGCConfig(gc_builder.build());
  }
  return builder.build();
}

inline bool validate_hbc_v99(
    const uint8_t *bytes,
    size_t len,
    uint32_t *out_version,
    std::string *out_error) {
  if (bytes == nullptr || len < 12) {
    if (out_version) *out_version = 0;
    if (out_error) *out_error = "HBC buffer shorter than header";
    return false;
  }
  const uint32_t version = static_cast<uint32_t>(bytes[8]) |
                           (static_cast<uint32_t>(bytes[9]) << 8) |
                           (static_cast<uint32_t>(bytes[10]) << 16) |
                           (static_cast<uint32_t>(bytes[11]) << 24);
  if (out_version) *out_version = version;
  const bool valid_magic =
      (bytes[0] == 0xc6 && bytes[1] == 0x1f && bytes[2] == 0xbc && bytes[3] == 0x03);
  if (!valid_magic || version != 99) {
    if (out_error) *out_error = "Expected HBC v99 magic c61fbc03";
    return false;
  }
  return true;
}

inline void install_shared_vm_proof(
    ::facebook::jsi::Runtime &runtime,
    const char *engine_label,
    bool eval_source_supported) {
  using namespace ::facebook;
  if (!runtime.global().getProperty(runtime, "cavettoVmProof").isUndefined()) {
    return;
  }
  auto proof_name = jsi::PropNameID::forUtf8(runtime, std::string("cavettoVmProof"));
  std::string engine_str(engine_label ? engine_label : "hermes");
  auto proof_fn = jsi::Function::createFromHostFunction(
      runtime, proof_name, 0,
      [engine_str, eval_source_supported](
          jsi::Runtime &r, const jsi::Value &, const jsi::Value *, size_t) -> jsi::Value {
        auto obj = jsi::Object(r);
        obj.setProperty(r, "engine", jsi::String::createFromUtf8(r, engine_str));
        obj.setProperty(r, "vmMode", jsi::String::createFromUtf8(r, "full"));
        obj.setProperty(r, "bytecodeVersion", jsi::Value(99));
        obj.setProperty(r, "inHermesRuntime", jsi::Value(true));
        obj.setProperty(r, "evalSourceSupported", jsi::Value(eval_source_supported));
        return obj;
      });
  runtime.global().setProperty(runtime, proof_name, std::move(proof_fn));
}

} // namespace cavetto_hermes
