#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include "Source.h"
#include "pluginterfaces/base/ibstream.h"
#include "pluginterfaces/base/ipluginbase.h"
#include "pluginterfaces/gui/iplugview.h"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"
#include "pluginterfaces/vst/ivstparameterchanges.h"
#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstring>
#include <new>

namespace nowsub {
namespace {
using namespace Steinberg;
using namespace Steinberg::Vst;

const TUID componentId = INLINE_UID(0x7A473A39, 0x640F4823, 0xA4AB02F4, 0x98C0F73B);
constexpr ParamID bypassId = 0;
constexpr char product[] = "NowSub！";

bool equal(const TUID a, const FUID& b) { return std::memcmp(a, b.toTUID(), 16) == 0; }

template<class Char, size_t Size>
void text(Char (&out)[Size], const char* value) {
    size_t index = 0;
    while (index + 1 < Size && value[index]) {
        out[index] = static_cast<Char>(value[index]);
        ++index;
    }
    out[index] = 0;
}

class LaunchView final : public IPlugView {
public:
    LaunchView(IEditController& controller, const Source& source) : controller_(controller), source_(source) { controller_.addRef(); }
    ~LaunchView() { removed(); controller_.release(); }

    uint32 PLUGIN_API addRef() override { return ++refs_; }
    uint32 PLUGIN_API release() override { const auto refs = --refs_; if (!refs) delete this; return refs; }
    tresult PLUGIN_API queryInterface(const TUID id, void** out) override {
        if (!out) return kInvalidArgument;
        *out = nullptr;
        if (!equal(id, FUnknown::iid) && !equal(id, IPlugView::iid)) return kNoInterface;
        *out = static_cast<IPlugView*>(this);
        addRef();
        return kResultOk;
    }
    tresult PLUGIN_API isPlatformTypeSupported(FIDString type) override {
        return type && std::strcmp(type, kPlatformTypeHWND) == 0 ? kResultTrue : kResultFalse;
    }
    tresult PLUGIN_API attached(void* parent, FIDString type) override {
        if (!parent || label_ || isPlatformTypeSupported(type) != kResultTrue) return kResultFalse;
        const char* error = source_.open();
        wchar_t message[256] = L"已打开 NowSub！的语音识别设置";
        if (error) MultiByteToWideChar(CP_UTF8, 0, error, -1, message, _countof(message));
        label_ = CreateWindowExW(0, L"STATIC", message, WS_CHILD | WS_VISIBLE | SS_CENTER,
            8, 10, 344, 54, static_cast<HWND>(parent), nullptr, nullptr, nullptr);
        if (label_) SendMessageW(label_, WM_SETFONT, reinterpret_cast<WPARAM>(GetStockObject(DEFAULT_GUI_FONT)), TRUE);
        return label_ ? kResultOk : kResultFalse;
    }
    tresult PLUGIN_API removed() override {
        if (label_) DestroyWindow(label_);
        label_ = nullptr;
        return kResultOk;
    }
    tresult PLUGIN_API getSize(ViewRect* out) override {
        if (!out) return kInvalidArgument;
        *out = {0, 0, 360, 70};
        return kResultOk;
    }
    tresult PLUGIN_API onSize(ViewRect*) override { return kResultOk; }
    tresult PLUGIN_API onWheel(float) override { return kResultFalse; }
    tresult PLUGIN_API onKeyDown(char16, int16, int16) override { return kResultFalse; }
    tresult PLUGIN_API onKeyUp(char16, int16, int16) override { return kResultFalse; }
    tresult PLUGIN_API onFocus(TBool) override { return kResultOk; }
    tresult PLUGIN_API setFrame(IPlugFrame*) override { return kResultOk; }
    tresult PLUGIN_API canResize() override { return kResultFalse; }
    tresult PLUGIN_API checkSizeConstraint(ViewRect* size) override { return getSize(size); }

private:
    IEditController& controller_;
    const Source& source_;
    std::atomic<uint32> refs_{1};
    HWND label_{};
};

class Plugin final : public IComponent, public IAudioProcessor, public IEditController {
public:
    uint32 PLUGIN_API addRef() override { return ++refs_; }
    uint32 PLUGIN_API release() override { const auto refs = --refs_; if (!refs) delete this; return refs; }
    tresult PLUGIN_API queryInterface(const TUID id, void** out) override {
        if (!out) return kInvalidArgument;
        *out = nullptr;
        if (equal(id, FUnknown::iid) || equal(id, IPluginBase::iid) || equal(id, IComponent::iid))
            *out = static_cast<IComponent*>(this);
        else if (equal(id, IAudioProcessor::iid)) *out = static_cast<IAudioProcessor*>(this);
        else if (equal(id, IEditController::iid)) *out = static_cast<IEditController*>(this);
        else return kNoInterface;
        addRef();
        return kResultOk;
    }
    tresult PLUGIN_API initialize(FUnknown*) override { return kResultOk; }
    tresult PLUGIN_API terminate() override { source_.close(); return kResultOk; }
    tresult PLUGIN_API getControllerClassId(TUID) override { return kNotImplemented; }
    tresult PLUGIN_API setIoMode(IoMode) override { return kResultOk; }

    int32 PLUGIN_API getBusCount(MediaType media, BusDirection direction) override {
        return media == kAudio && (direction == kInput || direction == kOutput) ? 1 : 0;
    }
    tresult PLUGIN_API getBusInfo(MediaType media, BusDirection direction, int32 index, BusInfo& info) override {
        if (index != 0 || !getBusCount(media, direction)) return kInvalidArgument;
        info = {};
        info.mediaType = media;
        info.direction = direction;
        info.channelCount = channels_;
        info.busType = kMain;
        info.flags = BusInfo::kDefaultActive;
        text(info.name, direction == kInput ? "Input" : "Output");
        return kResultOk;
    }
    tresult PLUGIN_API getRoutingInfo(RoutingInfo& in, RoutingInfo& out) override {
        if (in.mediaType != kAudio || in.busIndex != 0) return kResultFalse;
        out = in;
        return kResultOk;
    }
    tresult PLUGIN_API activateBus(MediaType media, BusDirection direction, int32 index, TBool) override {
        return index == 0 && getBusCount(media, direction) ? kResultOk : kInvalidArgument;
    }
    tresult PLUGIN_API setBusArrangements(SpeakerArrangement* in, int32 ni, SpeakerArrangement* out, int32 no) override {
        if (ni != 1 || no != 1 || !in || !out || *in != *out || (*in != SpeakerArr::kMono && *in != SpeakerArr::kStereo))
            return kResultFalse;
        channels_ = *in == SpeakerArr::kMono ? 1 : 2;
        return kResultOk;
    }
    tresult PLUGIN_API getBusArrangement(BusDirection direction, int32 index, SpeakerArrangement& arr) override {
        if (index || !getBusCount(kAudio, direction)) return kInvalidArgument;
        arr = channels_ == 1 ? SpeakerArr::kMono : SpeakerArr::kStereo;
        return kResultOk;
    }
    tresult PLUGIN_API canProcessSampleSize(int32 size) override { return size == kSample32 ? kResultTrue : kResultFalse; }
    tresult PLUGIN_API setupProcessing(ProcessSetup& setup) override {
        if (setup.symbolicSampleSize != kSample32 || !std::isfinite(setup.sampleRate) ||
            setup.sampleRate < 8000 || setup.sampleRate > 384000 || setup.maxSamplesPerBlock <= 0) return kInvalidArgument;
        rate_ = uint32(setup.sampleRate);
        return kResultOk;
    }
    tresult PLUGIN_API setActive(TBool enabled) override {
        // Hosts may suspend the processing callback for bypass. The publication
        // is kept until the host actually releases this instance.
        return !enabled || source_.prepare(rate_, uint32(channels_)) ? kResultOk : kResultFalse;
    }
    tresult PLUGIN_API setProcessing(TBool) override { return kResultOk; }
    uint32 PLUGIN_API getLatencySamples() override { return 0; }
    uint32 PLUGIN_API getTailSamples() override { return 0; }

    tresult PLUGIN_API process(ProcessData& data) override {
        if (auto* edits = data.inputParameterChanges) {
            for (int32 i = 0; i < edits->getParameterCount(); ++i) {
                auto* queue = edits->getParameterData(i);
                if (!queue || queue->getParameterId() != bypassId || queue->getPointCount() <= 0) continue;
                int32 offset{};
                ParamValue value{};
                if (queue->getPoint(queue->getPointCount() - 1, offset, value) == kResultOk)
                    bypassed_.store(value >= .5, std::memory_order_relaxed);
            }
        }
        if (data.numSamples <= 0) return kResultOk;
        if (data.symbolicSampleSize != kSample32 || data.numInputs != 1 || data.numOutputs != 1
            || !data.inputs || !data.outputs) return kInvalidArgument;
        const auto& in = data.inputs[0];
        auto& out = data.outputs[0];
        if (in.numChannels != channels_ || out.numChannels != channels_ || !in.channelBuffers32 || !out.channelBuffers32)
            return kInvalidArgument;
        const float* audio[2]{};
        const auto frames = uint32(data.numSamples);
        for (int32 channel = 0; channel < channels_; ++channel) {
            if (!(in.silenceFlags & (uint64(1) << channel))) audio[channel] = in.channelBuffers32[channel];
        }
        if (data.processMode != kOffline && !bypassed_.load(std::memory_order_relaxed))
            source_.write(audio[0], audio[1], frames);
        out.silenceFlags = 0;
        for (int32 channel = 0; channel < channels_; ++channel) {
            auto* output = out.channelBuffers32[channel];
            if (!output) return kInvalidArgument;
            if (!audio[channel]) {
                std::fill_n(output, frames, 0.0f);
                out.silenceFlags |= uint64(1) << channel;
            } else if (output != audio[channel]) {
                std::memmove(output, audio[channel], size_t(frames) * sizeof(float));
            }
        }
        return kResultOk;
    }

    tresult PLUGIN_API setState(IBStream* stream) override {
        unsigned char value{};
        int32 length{};
        if (!stream || stream->read(&value, 1, &length) != kResultOk || length != 1 || value > 1) return kResultFalse;
        bypassed_.store(value != 0, std::memory_order_relaxed);
        return kResultOk;
    }
    tresult PLUGIN_API getState(IBStream* stream) override {
        unsigned char value = bypassed_.load(std::memory_order_relaxed);
        int32 length{};
        return stream && stream->write(&value, 1, &length) == kResultOk && length == 1 ? kResultOk : kResultFalse;
    }
    tresult PLUGIN_API setComponentState(IBStream* stream) override { return setState(stream); }
    int32 PLUGIN_API getParameterCount() override { return 1; }
    tresult PLUGIN_API getParameterInfo(int32 index, ParameterInfo& info) override {
        if (index != 0) return kInvalidArgument;
        info = {};
        info.id = bypassId;
        info.stepCount = 1;
        info.flags = ParameterInfo::kCanAutomate | ParameterInfo::kIsBypass;
        text(info.title, "Bypass");
        text(info.shortTitle, "Bypass");
        return kResultOk;
    }
    tresult PLUGIN_API getParamStringByValue(ParamID id, ParamValue value, String128 out) override {
        if (id != bypassId || !out) return kInvalidArgument;
        out[0] = value >= .5 ? u'1' : u'0';
        out[1] = 0;
        return kResultOk;
    }
    tresult PLUGIN_API getParamValueByString(ParamID id, TChar* value, ParamValue& out) override {
        if (id != bypassId || !value || (value[0] != u'0' && value[0] != u'1') || value[1]) return kInvalidArgument;
        out = value[0] == u'1' ? 1 : 0;
        return kResultOk;
    }
    ParamValue PLUGIN_API normalizedParamToPlain(ParamID, ParamValue value) override { return value >= .5 ? 1 : 0; }
    ParamValue PLUGIN_API plainParamToNormalized(ParamID, ParamValue value) override { return value >= .5 ? 1 : 0; }
    ParamValue PLUGIN_API getParamNormalized(ParamID) override { return bypassed_.load(std::memory_order_relaxed) ? 1 : 0; }
    tresult PLUGIN_API setParamNormalized(ParamID id, ParamValue value) override {
        if (id != bypassId) return kInvalidArgument;
        bypassed_.store(value >= .5, std::memory_order_relaxed);
        return kResultOk;
    }
    tresult PLUGIN_API setComponentHandler(IComponentHandler*) override { return kResultOk; }
    IPlugView* PLUGIN_API createView(FIDString name) override {
        return name && std::strcmp(name, ViewType::kEditor) == 0 ? new (std::nothrow) LaunchView(*this, source_) : nullptr;
    }
    const char* open() const { return source_.open(); }

private:
    std::atomic<uint32> refs_{1};
    std::atomic<bool> bypassed_{false};
    Source source_{"vst3", NOWSUB_VERSION};
    int32 channels_ = 2;
    uint32 rate_ = 48000;
};

class Factory final : public IPluginFactory2 {
public:
    uint32 PLUGIN_API addRef() override { return ++refs_; }
    uint32 PLUGIN_API release() override { const auto refs = --refs_; if (!refs) delete this; return refs; }
    tresult PLUGIN_API queryInterface(const TUID id, void** out) override {
        if (!out) return kInvalidArgument;
        *out = nullptr;
        if (!equal(id, FUnknown::iid) && !equal(id, IPluginFactory::iid) && !equal(id, IPluginFactory2::iid))
            return kNoInterface;
        *out = static_cast<IPluginFactory2*>(this);
        addRef();
        return kResultOk;
    }
    tresult PLUGIN_API getFactoryInfo(PFactoryInfo* out) override {
        if (!out) return kInvalidArgument;
        *out = {};
        text(out->vendor, "Audcore");
        return kResultOk;
    }
    int32 PLUGIN_API countClasses() override { return 1; }
    tresult PLUGIN_API getClassInfo(int32 index, PClassInfo* out) override {
        if (index || !out) return kInvalidArgument;
        classInfo(*out);
        return kResultOk;
    }
    tresult PLUGIN_API getClassInfo2(int32 index, PClassInfo2* out) override {
        if (index || !out) return kInvalidArgument;
        classInfo(*out);
        text(out->subCategories, "Fx|Tools");
        text(out->vendor, "Audcore");
        text(out->version, NOWSUB_VERSION);
        text(out->sdkVersion, "VST 3");
        return kResultOk;
    }
    tresult PLUGIN_API createInstance(FIDString id, FIDString requested, void** out) override {
        if (!id || !requested || !out) return kInvalidArgument;
        *out = nullptr;
        if (std::memcmp(id, componentId, sizeof(componentId))) return kNoInterface;
        try {
            auto* plugin = new Plugin;
            const auto result = plugin->queryInterface(requested, out);
            plugin->release();
            return result;
        } catch (...) { return kResultFalse; }
    }
private:
    template<class Info>
    void classInfo(Info& out) {
        out = {};
        std::memcpy(out.cid, componentId, sizeof(componentId));
        out.cardinality = PClassInfo::kManyInstances;
        text(out.category, kVstAudioEffectClass);
        text(out.name, product);
    }
    std::atomic<uint32> refs_{1};
};
}
}

extern "C" __declspec(dllexport) Steinberg::IPluginFactory* PLUGIN_API GetPluginFactory() {
    return new (std::nothrow) nowsub::Factory;
}
extern "C" __declspec(dllexport) bool InitDll() { return true; }
extern "C" __declspec(dllexport) bool ExitDll() { return true; }
extern "C" __declspec(dllexport) const char* PLUGIN_API AudcoreOpenExternalEditorV1(Steinberg::Vst::IComponent* component) {
    return component ? static_cast<nowsub::Plugin*>(component)->open() : "实时字幕 VST3 不可用。";
}
extern "C" __declspec(dllexport) bool PLUGIN_API AudcoreStayLoadedWhenBypassedV1() { return true; }
