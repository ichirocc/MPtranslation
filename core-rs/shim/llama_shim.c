/* Thin C layer over llama.h: only plain scalars and opaque pointers cross into
   Rust, so the Rust side never depends on llama.cpp struct layouts. */
#include "llama.h"
#include <string.h>

void magi_llama_backend_init(void) { llama_backend_init(); }
void magi_llama_backend_free(void) { llama_backend_free(); }

struct llama_model* magi_llama_load_model(const char* path) {
    struct llama_model_params mp = llama_model_default_params();
    mp.load_mode = LLAMA_LOAD_MODE_MMAP;
    mp.n_gpu_layers = 0;
    return llama_model_load_from_file(path, mp);
}
void magi_llama_free_model(struct llama_model* m) { llama_model_free(m); }

struct llama_context* magi_llama_new_context(struct llama_model* m, int n_ctx, int n_batch, int n_threads) {
    struct llama_context_params cp = llama_context_default_params();
    cp.n_ctx = (uint32_t)n_ctx;
    cp.n_batch = (uint32_t)n_batch;
    cp.n_threads = n_threads;
    cp.n_threads_batch = n_threads;
    return llama_init_from_model(m, cp);
}
void magi_llama_free_context(struct llama_context* c) { llama_free(c); }

/* Light repetition penalty before greedy decoding (No.36). */
struct llama_sampler* magi_llama_new_sampler(const struct llama_model* m) {
    struct llama_sampler* s = llama_sampler_chain_init(llama_sampler_chain_default_params());
    llama_sampler_chain_add(s, llama_sampler_init_penalties(llama_vocab_n_tokens(llama_model_get_vocab(m)), 64, 1.1f, 0.0f, 0.0f));
    llama_sampler_chain_add(s, llama_sampler_init_greedy());
    return s;
}
void magi_llama_free_sampler(struct llama_sampler* s) { llama_sampler_free(s); }
void magi_llama_reset_sampler(struct llama_sampler* s) { llama_sampler_reset(s); }
int32_t magi_llama_sample(struct llama_sampler* s, struct llama_context* c) { return llama_sampler_sample(s, c, -1); }

void magi_llama_clear_memory(struct llama_context* c) { llama_memory_clear(llama_get_memory(c), true); }

int magi_llama_decode(struct llama_context* c, int32_t* tokens, int32_t n) {
    return llama_decode(c, llama_batch_get_one(tokens, n));
}

/* Returns the token count, or -needed when n_max is too small. */
int32_t magi_llama_tokenize(const struct llama_model* m, const char* text, int32_t len, int32_t* out, int32_t n_max, int add_bos, int special) {
    return llama_tokenize(llama_model_get_vocab(m), text, len, out, n_max, add_bos != 0, special != 0);
}
int32_t magi_llama_token_to_piece(const struct llama_model* m, int32_t tok, char* buf, int32_t len, int special) {
    return llama_token_to_piece(llama_model_get_vocab(m), tok, buf, len, 0, special != 0);
}
int magi_llama_is_eog(const struct llama_model* m, int32_t tok) { return llama_vocab_is_eog(llama_model_get_vocab(m), tok) ? 1 : 0; }

struct llama_adapter_lora* magi_llama_lora_init(struct llama_model* m, const char* path) { return llama_adapter_lora_init(m, path); }
void magi_llama_lora_free(struct llama_adapter_lora* a) { llama_adapter_lora_free(a); }
/* a == NULL removes every adapter. */
int magi_llama_set_lora(struct llama_context* c, struct llama_adapter_lora* a, float scale) {
    if (!a) return llama_set_adapters_lora(c, NULL, 0, NULL);
    return llama_set_adapters_lora(c, &a, 1, &scale);
}
