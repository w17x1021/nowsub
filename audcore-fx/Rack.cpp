#include "audcore_fx.h"
#include "Source.h"
#include <cstring>

namespace {
constexpr char code[] = "SUBTITLE";
constexpr char fuid[] = "730817AE51FC4734854DF8DF317646D2";
constexpr char definition[] = R"({"code":"SUBTITLE","vendor":"声核","label":{"zh-CN":"实时字幕","en":"Live Captions","ja":"字幕"},"fuid":"730817AE51FC4734854DF8DF317646D2","state":"SubtitleState","primary":"","sidechain":false,"stay_loaded_when_bypassed":true,"unique_instance":true,"vst3_class_ids":["393A477A0F642348A4AB02F498C0F73B"],"parameters":[],"groups":[],"actions":[{"id":"open_subtitle","label":{"zh-CN":"打开实时字幕","en":"Open Captions","ja":"字幕を開く"}}],"visual":{"component":"none"}})";
void* create() {
    try { return new nowsub::Source("fx", NOWSUB_VERSION); } catch (...) { return nullptr; }
}
void destroy(void* value) { delete static_cast<nowsub::Source*>(value); }

int prepare(void* value, uint32_t rate, uint32_t frames, uint32_t channels, uint32_t* latency) {
    if (!value || !latency || !frames || !static_cast<nowsub::Source*>(value)->prepare(rate, channels)) return 0;
    *latency = 0;
    return 1;
}

void process(void* value, float* audio, const float*, uint32_t frames, double) {
    if (value) static_cast<nowsub::Source*>(value)->write(audio, frames);
}

float get(void*, uint32_t) { return 0; }
int set(void*, uint32_t, float) { return 0; }
uint32_t save(void*, uint8_t* data, uint32_t size) { if (data && size) data[0] = 1; return !data || size ? 1 : 0; }
int restore(void*, const uint8_t* data, uint32_t size) { return size == 0 || (size == 1 && data && data[0] == 1); }
void visualActive(void*, int) {}
uint32_t visual(void*, float*, uint32_t) { return 0; }

const AudcoreFxRack rack{sizeof(AudcoreFxRack), 2, code, fuid, NOWSUB_VERSION, create, destroy, prepare, process,
    get, set, save, restore, visualActive, visual};
}

extern "C" const AudcoreFxRack* audcore_fx_get_rack(uint32_t abi) { return abi == 2 ? &rack : nullptr; }
extern "C" const char* audcore_fx_get_definition(uint32_t abi, uint32_t* size) {
    if (abi != 1 || !size) return nullptr;
    *size = sizeof(definition) - 1;
    return definition;
}

extern "C" AUDCORE_FX_EXPORT const char* audcore_fx_rack_open_external(void* value) {
    return value ? static_cast<nowsub::Source*>(value)->open() : "实时字幕效果器不可用。";
}

extern "C" AUDCORE_FX_EXPORT int audcore_fx_rack_action(void* value, const char* command) {
    return command && std::strcmp(command, "open_subtitle") == 0 && !audcore_fx_rack_open_external(value);
}
