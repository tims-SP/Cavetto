// Linux dev-cli acceptance worker. One JSContext and application global per
// generation. No shell, filesystem, network or process APIs in the JS realm.
#include <jsapi.h>
#include <jsfriendapi.h>
#include <js/CallAndConstruct.h>
#include <js/CompilationAndEvaluation.h>
#include <js/Conversions.h>
#include <js/GlobalObject.h>
#include <js/Initialization.h>
#include <js/SourceText.h>
#include <unistd.h>
#include <iostream>
#include <string>

static const JSClass appClass = {"Cavetto", JSCLASS_GLOBAL_FLAGS,
                                 &JS::DefaultGlobalClassOps};

static bool evaluate(JSContext* cx, const std::string& url,
                     const std::string& source, JS::MutableHandleValue result) {
    JS::CompileOptions options(cx);
    options.setFileAndLine(url.c_str(), 1);
    JS::SourceText<mozilla::Utf8Unit> text;
    return text.init(cx, source.data(), source.size(), JS::SourceOwnership::Borrowed)
        && JS::Evaluate(cx, options, text, result);
}

// Keep the result encoder rooted outside globalThis. Application code only
// receives the existing cavettoEmit(jsonBatch) binding.
static const char bootstrap[] = R"js(
(() => {
    const {parse, stringify} = JSON;
    const describe = String;
    let batches = [];
    globalThis.queueMicrotask = callback => { Promise.resolve().then(callback); };
    globalThis.cavettoEmit = batch => { batches.push(parse(batch)); };
    return (ok, value) => {
        const pending = batches;
        batches = [];
        if (!ok) return stringify({ok, error: describe(value)});
        const valueType = value === null ? "null" : typeof value;
        try {
            if (valueType === "bigint" || valueType === "symbol" ||
                valueType === "function" || (valueType === "number" && !Number.isFinite(value)))
                value = describe(value);
            return stringify({ok, valueType, value: value ?? null, batches: pending});
        } catch (e) {
            return stringify({ok:false, error:describe(e)});
        }
    };
})()
)js";

static bool serve(JSContext* cx) {
    JS::RootedObject global(cx, JS_NewGlobalObject(cx, &appClass, nullptr,
        JS::FireOnNewGlobalHook, JS::RealmOptions()));
    if (!global) return false;
    JSAutoRealm realm(cx, global);
    JS::RootedValue encode(cx);
    if (!JS::InitRealmStandardClasses(cx) ||
        !evaluate(cx, "cavetto://bootstrap", bootstrap, &encode)) return false;
    std::cout << JS_GetImplementationVersion() << std::endl;
    size_t urlSize, sourceSize;
    while (std::cin >> urlSize >> sourceSize) {
        if (std::cin.get() != '\n') return false;
        std::string url(urlSize, 0), source(sourceSize, 0);
        if (!std::cin.read(url.data(), urlSize) ||
            !std::cin.read(source.data(), sourceSize)) return false;
        // Bound runaway scripts (including Promise jobs) to this worker.
        alarm(5);
        JS::RootedValueArray<2> args(cx);
        bool ok = evaluate(cx, url, source, args[1]);
        args[0].setBoolean(ok);
        if (!ok) {
            if (!JS_GetPendingException(cx, args[1])) return false;
            JS_ClearPendingException(cx);
        }
        js::RunJobs(cx);
        JS::RootedValue result(cx);
        if (!JS::Call(cx, JS::UndefinedHandleValue, encode, args, &result) ||
            !result.isString()) return false;
        JS::RootedString str(cx, result.toString());
        JS::UniqueChars bytes = JS_EncodeStringToUTF8(cx, str);
        if (!bytes) return false;
        std::cout << bytes.get() << std::endl;
        alarm(0);
    }
    return std::cin.eof();
}

int main() {
    if (!JS_Init()) return 1;
    JSContext* cx = JS_NewContext(64 * 1024 * 1024);
    bool ok = cx && js::UseInternalJobQueues(cx) &&
        JS::InitSelfHostedCode(cx) && serve(cx);
    if (cx) JS_DestroyContext(cx);
    JS_ShutDown();
    return ok ? 0 : 1;
}
