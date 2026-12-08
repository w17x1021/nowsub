#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include "Source.h"
#include <algorithm>
#include <array>
#include <atomic>
#include <cstring>
#include <filesystem>
#include <memory>
#include <string>
#include <string_view>

namespace nowsub {
namespace {
namespace fs = std::filesystem;
constexpr ULONG_PTR audcoreInputMessage = 0x4e534658;
std::atomic<uint32_t> nextId{0};

fs::path desktopExecutable(const fs::path& directory) {
    if (!directory.is_absolute() || !fs::is_directory(directory)) return {};
    const auto installed = directory / L"NowSub.exe";
    if (fs::is_regular_file(installed)) return installed;
    fs::path portable;
    for (const auto& item : fs::directory_iterator(directory)) {
        auto name = item.path().filename().wstring();
        if (item.is_regular_file() && name.starts_with(L"NowSub-v") && name.ends_with(L"-portable.exe")) {
            // A directory with multiple portable executables has no unambiguous entry point.
            if (!portable.empty()) return {};
            portable = item.path();
        }
    }
    return portable;
}

std::wstring environment(const wchar_t* key) {
    std::array<wchar_t, 32768> value{};
    const auto size = GetEnvironmentVariableW(key, value.data(), DWORD(value.size()));
    return size && size < value.size() ? std::wstring(value.data(), size) : std::wstring();
}

bool supportsInputLock(const fs::path& executable) {
    DWORD ignored{};
    const auto size = GetFileVersionInfoSizeW(executable.c_str(), &ignored);
    if (!size) return false;
    auto version = std::make_unique<BYTE[]>(size);
    if (!GetFileVersionInfoW(executable.c_str(), 0, size, version.get())) return false;
    VS_FIXEDFILEINFO* info{};
    UINT length{};
    if (!VerQueryValueW(version.get(), L"\\", reinterpret_cast<void**>(&info), &length)
        || length < sizeof(*info) || info->dwSignature != 0xfeef04bd) return false;
    constexpr DWORD minimumMajorMinor = 2;
    return info->dwProductVersionMS > minimumMajorMinor
        || (info->dwProductVersionMS == minimumMajorMinor && HIWORD(info->dwProductVersionLS) >= 20);
}

const char* openNowSub(const std::string& source, bool ready) {
    if (!ready) return "实时字幕插入点尚未就绪，请启动声核音频并确认效果器在线。";
    struct Request { const std::string& name; bool accepted = false; bool found = false; } request{source};
    EnumWindows([](HWND window, LPARAM data) -> BOOL {
        wchar_t name[32]{};
        if (!GetClassNameW(window, name, _countof(name)) || wcscmp(name, L"NowSub.Tray") != 0) return TRUE;
        auto& request = *reinterpret_cast<Request*>(data);
        request.found = true;
        COPYDATASTRUCT message{audcoreInputMessage, DWORD(request.name.size() + 1), const_cast<char*>(request.name.c_str())};
        DWORD_PTR accepted{};
        DWORD pid{};
        GetWindowThreadProcessId(window, &pid);
        if (pid) AllowSetForegroundWindow(pid);
        request.accepted = SendMessageTimeoutW(window, WM_COPYDATA, 0, reinterpret_cast<LPARAM>(&message),
            SMTO_ABORTIFHUNG | SMTO_BLOCK, 500, &accepted) && accepted;
        return !request.accepted;
    }, reinterpret_cast<LPARAM>(&request));
    if (request.accepted) return nullptr;

    const auto custom = environment(L"NOWSUB_HOME");
    const auto local = environment(L"LOCALAPPDATA");
    auto executable = desktopExecutable(fs::path(custom));
    if (executable.empty() && !local.empty()) executable = desktopExecutable(fs::path(local) / L"NowSub" / L"runtime");
    if (executable.empty()) {
        return request.found
            ? "当前 NowSub！无法接收效果器输入。请打开 NowSub！ v0.2.20 或更新版本后重试。"
            : "请先打开 NowSub！ v0.2.20 或更新版本再重试，便携版也可以。";
    }
    if (!supportsInputLock(executable)) return "请升级到 NowSub！ v0.2.20 或更新版本，再打开实时字幕。";

    std::wstring command = L"\"" + executable.wstring() + L"\" --audcore-input "
        + std::wstring(source.begin(), source.end());
    STARTUPINFOW startup{};
    startup.cb = sizeof(startup);
    PROCESS_INFORMATION process{};
    if (!CreateProcessW(executable.c_str(), command.data(), nullptr, nullptr, FALSE,
        BELOW_NORMAL_PRIORITY_CLASS, nullptr, executable.parent_path().c_str(), &startup, &process)) {
        return "无法启动 NowSub！程序，请直接打开后重试。";
    }
    CloseHandle(process.hThread);
    CloseHandle(process.hProcess);
    return nullptr;
}

}

Source::Source(const char* kind, const char* productVersion) {
    const auto id = nextId.fetch_add(1, std::memory_order_relaxed) + 1;
    std::string version = productVersion;
    std::replace(version.begin(), version.end(), '.', '-');
    name_ = std::string("nowsub-") + kind + "-v" + version + "-" + std::to_string(GetCurrentProcessId())
        + "-" + std::to_string(GetTickCount64()) + "-" + std::to_string(id);
    alias_ = "实时字幕 #" + std::to_string(id);
}

Source::~Source() { close(); }

void Source::close() {
    if (sender_) aud_io_sender_close(sender_);
    sender_ = nullptr;
}

bool Source::prepare(uint32_t rate, uint32_t channels) {
    if (rate < 8000 || rate > 384000 || channels < 1 || channels > 2) return false;
    const aud_io_format format{rate, channels, AUD_IO_F32, 0};
    if (sender_) {
        if (aud_io_sender_set_format(sender_, &format) != AUD_IO_OK) return false;
    } else {
        if (aud_io_sender_open(name_.c_str(), &format, &sender_) != AUD_IO_OK) return false;
        aud_io_sender_set_alias(sender_, alias_.c_str());
    }
    channels_ = channels;
    return true;
}

void Source::write(const float* stereo, uint32_t frames) {
    if (!sender_ || !stereo) return;
    for (uint32_t first = 0; first < frames;) {
        const auto count = std::min(packetFrames, frames - first);
        const float* data = stereo + size_t(first) * 2;
        if (channels_ == 1) {
            for (uint32_t i = 0; i < count; ++i) samples_[i] = data[size_t(i) * 2];
            data = samples_.data();
        }
        aud_io_sender_write(sender_, data, size_t(count) * channels_ * sizeof(float), count);
        first += count;
    }
}

void Source::write(const float* left, const float* right, uint32_t frames) {
    if (!sender_) return;
    for (uint32_t first = 0; first < frames;) {
        const auto count = std::min(packetFrames, frames - first);
        for (uint32_t i = 0; i < count; ++i) {
            samples_[size_t(i) * channels_] = left ? left[first + i] : 0;
            if (channels_ == 2) samples_[size_t(i) * 2 + 1] = right ? right[first + i] : 0;
        }
        aud_io_sender_write(sender_, samples_.data(), size_t(count) * channels_ * sizeof(float), count);
        first += count;
    }
}

const char* Source::open() const noexcept {
    try { return openNowSub(name_, sender_ != nullptr); }
    catch (...) { return "无法读取 NowSub！程序位置，请先打开 NowSub！再重试。"; }
}
}
