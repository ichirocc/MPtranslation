#pragma once

#ifdef _WIN32
  #ifdef MAGI_CORE_EXPORTS
    #define MAGI_API __declspec(dllexport)
  #else
    #define MAGI_API __declspec(dllimport)
  #endif
  #define MAGI_CALL __cdecl
#else
  #define MAGI_API
  #define MAGI_CALL
#endif

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef void (MAGI_CALL *magi_asr_callback_t)(int64_t utt_id, const char* text_utf8, const char* lang_utf8, double elapsed_ms, void* user_data);
typedef void (MAGI_CALL *magi_asr_partial_callback_t)(int64_t utt_id, const char* text_utf8, const char* lang_utf8, int32_t is_final, double elapsed_ms, void* user_data);
/* Japanese ASR result chosen by context refine: refined text and the greedy original. */
typedef void (MAGI_CALL *magi_asr_refined_callback_t)(int64_t utt_id, const char* refined_utf8, const char* original_utf8, void* user_data);
typedef void (MAGI_CALL *magi_trans_callback_t)(int64_t utt_id, const char* source_utf8, const char* translated_utf8, const char* pair_utf8, double elapsed_ms, void* user_data);
/* A translation in progress: the model's text so far for the first translation (at most every
   120 ms); the trans callback with the finished translation follows and replaces it. */
typedef void (MAGI_CALL *magi_trans_draft_callback_t)(int64_t utt_id, const char* source_utf8, const char* draft_utf8, const char* pair_utf8, void* user_data);
/* Another wording of a translation: state 0 = one was found (with its Japanese, "" when it is Japanese itself);
   then, once, 1 = the search is over or 2 = it was cut off, without texts. */
typedef void (MAGI_CALL *magi_alternative_callback_t)(int64_t search_id, const char* text_utf8, const char* japanese_utf8, int32_t state, void* user_data);
typedef void (MAGI_CALL *magi_status_callback_t)(const char* status_utf8, void* user_data);
/* Checks a ja <-> ne translation (ported from MagiTranslator's TranslationValidator). Returns 0 when it found
   no hard issue, a positive score when it did (larger = worse), or -1 when it does not check the pair.
   issues_buf receives a short ASCII list of the hard issue kinds ("NEGATION_LOST,NUMBER_LOST").
   Called on the translation worker thread; it must not call back into this library and must not throw. */
typedef int32_t (MAGI_CALL *magi_validate_callback_t)(const char* source_utf8, const char* source_lang, const char* translated_utf8,
                                                       const char* target_lang, char* issues_buf, int32_t issues_buf_size, void* user_data);

typedef struct {
    int32_t struct_size;
    const char* plamo_model_path;
    const char* lora_path;
    const char* parakeet_enc_path;
    const char* parakeet_dec_path;
    const char* parakeet_vocab_path;
    const char* nepali_path;          /* Parakeet_ne_v2.zip as downloaded; NULL: Nepali speech goes to Whisper */
    const char* vietnamese_path;       /* VietASR_v4.zip, or the folder of VietASR_encoder/decoder/joiner.int8.onnx and VietASR_tokens.txt; NULL: Vietnamese speech goes to Whisper */
    const char* whisper_enc_path;
    const char* whisper_dec_path;
    const char* whisper_vocab_path;
    int32_t max_threads;
    int32_t max_utterance_ms;
    int32_t vad_silence_ms;
} magi_config_t;

/* Threading: every function may be called from any thread. Callbacks run on the core's own threads
   (capture, recognition, translation), except a queue overflow reported by magi_translate_text, which is
   reported on the calling thread. No lock of the core is held while a callback runs (the validator runs
   while the translator is busy), so a callback may call any function, with these exceptions on the core's
   own threads: magi_init, magi_shutdown and magi_load_lora do nothing and fail, magi_start_listening fails
   on the capture thread, and magi_stop_listening there only asks the capture to stop.
   After magi_set_callbacks returns, a callback that was already running may still finish. */
MAGI_API int32_t MAGI_CALL magi_init(const magi_config_t* config);
/* 1 when the Nepali speech model / VietASR / Whisper is loaded. Listening to Nepali needs the Nepali model or Whisper, to Vietnamese VietASR or Whisper. */
MAGI_API int32_t MAGI_CALL magi_has_nepali(void);
MAGI_API int32_t MAGI_CALL magi_has_vietnamese(void);
MAGI_API int32_t MAGI_CALL magi_has_whisper(void);
MAGI_API int32_t MAGI_CALL magi_has_lora_error(void);
MAGI_API int32_t MAGI_CALL magi_has_whisper_unsupported(void);
MAGI_API void    MAGI_CALL magi_set_callbacks(magi_asr_callback_t on_asr, magi_trans_callback_t on_trans, magi_status_callback_t on_status, void* user_data);
MAGI_API void    MAGI_CALL magi_set_partial_callback(magi_asr_partial_callback_t on_partial);
MAGI_API void    MAGI_CALL magi_set_draft_callback(magi_trans_draft_callback_t on_draft);
MAGI_API void    MAGI_CALL magi_set_alternative_callback(magi_alternative_callback_t on_found);
/* Looks for up to 3 other wordings of the translation shown_utf8 of a short text (120 characters, ja <-> ne / vi), while
   nothing else is translated or recognised. Returns the id its results come with, 0 when they cannot be looked for.
   A new search gives up the one before it. */
MAGI_API int64_t MAGI_CALL magi_find_alternatives(const char* text_utf8, const char* source_lang, const char* target_lang, const char* shown_utf8);
/* Translates a short text once more with chosen_utf8 for its word word_utf8. The result comes as those of
   magi_find_alternatives (state 0, or 3 when it may say something else; then 1 or 2); 0 when it cannot be done. */
MAGI_API int64_t MAGI_CALL magi_write_with_word(const char* text_utf8, const char* source_lang, const char* target_lang, const char* word_utf8, const char* chosen_utf8);
/* Puts a translation back into the language it was made from, for the user to compare. The result comes as those of
   magi_find_alternatives (state 0, then 1; 2 when it was cut off); 0 when it cannot be done. */
MAGI_API int64_t MAGI_CALL magi_translate_back(const char* shown_utf8, const char* shown_lang, const char* original_lang);
MAGI_API void    MAGI_CALL magi_stop_alternatives(void);
MAGI_API void    MAGI_CALL magi_set_ja_refine_enabled(int32_t enabled);
/* With a validator, a translation that has a hard issue is made once more without the conversation history and
   the better of the two is kept; one that still has a hard issue is reported as status "check_meaning:KINDS".
   NULL uses the built-in checks (ja<->ne meaning checks in the core).
   Kept across magi_init / magi_shutdown. */
MAGI_API void    MAGI_CALL magi_set_validate_callback(magi_validate_callback_t on_validate);
MAGI_API void    MAGI_CALL magi_set_refined_callback(magi_asr_refined_callback_t on_refined);
/* source: 0 = Japanese ASR, 1 = typed Japanese, 2 = Japanese translation of the other side. */
MAGI_API void    MAGI_CALL magi_add_ja_context(const char* text_utf8, int32_t source);
/* Adds the words of a UTF-8 file (one per line, # comments) to the caregiving lexicon.
   Returns the number of words read, or -1. care_lexicon_ja.txt next to tokens.txt is read at init. */
MAGI_API int32_t MAGI_CALL magi_load_care_lexicon(const char* path_utf8);
/* The folder of the user's own words. It holds files with the names of the ones next to the models:
   care_lexicon_ja.txt, asr_replace.tsv (heard TAB right), glossary_ja_ne.tsv, glossary_ne_ja.tsv,
   glossary_ja_vi.tsv, phrases.tsv, phrases_ja_vi.tsv, my_words.tsv (the word table of the Android app). Both folders are read; this one counts first.
   Before magi_init it is only remembered; afterwards the words are read again at once (this waits for a
   translation in progress). 0 on success. */
MAGI_API int32_t MAGI_CALL magi_load_words(const char* dir_utf8);
/* Whether the tone of the Nepali or Vietnamese is carried into the Japanese (on at first). Counts from the next
   sentence. */
MAGI_API void    MAGI_CALL magi_set_ja_tone(int32_t on);
/* Whether my_words.tsv is used (on at first). Counts from the next magi_load_words or magi_init. */
MAGI_API void    MAGI_CALL magi_use_word_table(int32_t on);
/* Whether the readings of my_words.tsv put right what was heard, in Japanese (off at first). Counts from the next
   magi_load_words or magi_init. */
MAGI_API void    MAGI_CALL magi_use_words_by_sound(int32_t on);
/* Whether a Japanese recording ends at a short pause when the sentence is over (off at first). Counts from the next
   magi_start_listening. */
MAGI_API void    MAGI_CALL magi_end_at_sentence(int32_t on);
/* The voice model (CAM++) that cuts a recording where another person begins to speak, so that each one's words are an
   utterance of their own (the parts after the first get new ids). It is read at the first recording of 3 s or more.
   NULL or empty (as at first): recordings stay whole. */
MAGI_API void    MAGI_CALL magi_use_voice_model(const char* path_utf8);
/* After magi_shutdown: closes the files of the speech models, so that they can be deleted. */
MAGI_API void    MAGI_CALL magi_unload_models(void);
MAGI_API int32_t MAGI_CALL magi_start_listening(const char* source_lang, const char* target_lang);
MAGI_API void    MAGI_CALL magi_stop_listening(void);
MAGI_API int64_t MAGI_CALL magi_translate_text(const char* text_utf8, const char* source_lang, const char* target_lang);
/* The same for a cell of a picture: without the conversation history, and not kept in it. */
MAGI_API int64_t MAGI_CALL magi_translate_cell(const char* text_utf8, const char* source_lang, const char* target_lang);
MAGI_API int32_t MAGI_CALL magi_load_lora(const char* lora_path_utf8);
MAGI_API int64_t MAGI_CALL magi_clear_history(void);
MAGI_API void    MAGI_CALL magi_shutdown(void);

#ifdef __cplusplus
}
#endif