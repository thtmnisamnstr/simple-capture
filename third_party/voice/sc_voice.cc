#include "sc_voice.h"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <exception>
#include <memory>
#include <vector>

#include "onnxruntime_cxx_api.h"

#ifdef _WIN32
#include <windows.h>
#endif

struct ScVoice {
  Ort::Env env{ORT_LOGGING_LEVEL_ERROR, "sc-voice"};
  Ort::Session session{nullptr};
  Ort::RunOptions run;
  std::vector<Ort::Value> out;
  std::vector<int64_t> lengths;
};

namespace {

void tell(char* err, size_t len, const char* what) {
  if (len == 0) return;
  size_t n = std::min(std::strlen(what), len - 1);
  std::memcpy(err, what, n);
  err[n] = 0;
}

template <typename F>
bool guarded(char* err, size_t len, F f) {
  try {
    f();
    return true;
  } catch (const std::exception& e) {
    tell(err, len, e.what());
  } catch (...) {
    tell(err, len, "unknown error");
  }
  return false;
}

#ifdef _WIN32
std::vector<wchar_t> native(const char* path) {
  std::vector<wchar_t> w(MultiByteToWideChar(CP_UTF8, 0, path, -1, nullptr, 0));
  MultiByteToWideChar(CP_UTF8, 0, path, -1, w.data(), static_cast<int>(w.size()));
  w.push_back(0);
  return w;
}
#endif

}  // namespace

extern "C" ScVoice* sc_voice_open(const char* model, int threads, char* err, size_t err_len) {
  std::unique_ptr<ScVoice> v;
  bool ok = guarded(err, err_len, [&] {
    v = std::make_unique<ScVoice>();
    // Telemetry is not built in, but on Windows it would still write events to the local trace.
    v->env.DisableTelemetryEvents();
    Ort::SessionOptions o;
    o.SetIntraOpNumThreads(threads);
    o.SetInterOpNumThreads(1);
    // The next level up is made for one processor; operators.config has no kernels for it.
    o.SetGraphOptimizationLevel(ORT_ENABLE_EXTENDED);
    o.DisableCpuMemArena();
    o.AddConfigEntry("session.intra_op.allow_spinning", "0");
#ifdef _WIN32
    v->session = Ort::Session(v->env, native(model).data(), o);
#else
    v->session = Ort::Session(v->env, model, o);
#endif
  });
  return ok ? v.release() : nullptr;
}

extern "C" int sc_voice_say(ScVoice* v, const int64_t* ids, size_t ids_n, const float* style,
                            size_t style_n, float speed, const float** samples, size_t* samples_n,
                            const int64_t** lengths, size_t* lengths_n, char* err, size_t err_len) {
  bool ok = guarded(err, err_len, [&] {
    auto mem = Ort::MemoryInfo::CreateCpu(OrtDeviceAllocator, OrtMemTypeDefault);
    int64_t ids_shape[] = {1, static_cast<int64_t>(ids_n)};
    int64_t style_shape[] = {1, static_cast<int64_t>(style_n)};
    int64_t speed_shape[] = {1};
    Ort::Value in[] = {
        Ort::Value::CreateTensor<int64_t>(mem, const_cast<int64_t*>(ids), ids_n, ids_shape, 2),
        Ort::Value::CreateTensor<float>(mem, const_cast<float*>(style), style_n, style_shape, 2),
        Ort::Value::CreateTensor<float>(mem, &speed, 1, speed_shape, 1),
    };
    const char* in_names[] = {"input_ids", "style", "speed"};
    const char* out_names[] = {"waveform", "durations"};
    v->out.clear();
    v->out = v->session.Run(v->run, in_names, in, 3, out_names, 2);
    *samples = v->out[0].GetTensorData<float>();
    *samples_n = v->out[0].GetTensorTypeAndShapeInfo().GetElementCount();
    const float* steps = v->out[1].GetTensorData<float>();
    v->lengths.resize(v->out[1].GetTensorTypeAndShapeInfo().GetElementCount());
    std::transform(steps, steps + v->lengths.size(), v->lengths.begin(),
                   [](float s) { return static_cast<int64_t>(std::llround(s)); });
    *lengths = v->lengths.data();
    *lengths_n = v->lengths.size();
  });
  return ok ? 0 : 1;
}

extern "C" void sc_voice_stop(ScVoice* v, int stop) {
  guarded(nullptr, 0, [&] { stop ? v->run.SetTerminate() : v->run.UnsetTerminate(); });
}

extern "C" void sc_voice_close(ScVoice* v) { delete v; }
