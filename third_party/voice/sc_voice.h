// The whole of what the app asks of the voice model (docs/DECISIONS.md ADR-135). Text is UTF-8.
// Whatever fails writes a sentence to `err`.
#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct ScVoice ScVoice;

// NULL when the model can't be opened.
ScVoice* sc_voice_open(const char* model, int threads, char* err, size_t err_len);

// 0 when it worked. `samples` (24 kHz, one channel) and `lengths` (of each id, in steps of 600
// samples) belong to `v` and last until the next call.
int sc_voice_say(ScVoice* v, const int64_t* ids, size_t ids_n, const float* style, size_t style_n,
                 float speed, const float** samples, size_t* samples_n, const int64_t** lengths,
                 size_t* lengths_n, char* err, size_t err_len);

// From any thread: 1 makes what is being said, and anything said later, fail; 0 ends that.
void sc_voice_stop(ScVoice* v, int stop);

void sc_voice_close(ScVoice* v);

#ifdef __cplusplus
}
#endif
