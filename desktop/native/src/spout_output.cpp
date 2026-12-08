#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include "spout_output.h"
#include "SpoutDX.h"
#include <chrono>

SpoutOutput::SpoutOutput(HWND dispatch, UINT notice)
    : worker_(&SpoutOutput::run, this, dispatch, notice) {}

SpoutOutput::~SpoutOutput() {
    {
        const std::lock_guard lock(mutex_);
        stopping_ = true;
    }
    changed_.notify_one();
    worker_.join();
}

void SpoutOutput::submit(const BYTE* straight_rgba, unsigned width, unsigned height) {
    {
        const std::lock_guard lock(mutex_);
        pending_.width = width;
        pending_.height = height;
        pending_.pixels.resize(static_cast<size_t>(width) * height * 4);
        memcpy(pending_.pixels.data(), straight_rgba, pending_.pixels.size());
        dirty_ = true;
    }
    changed_.notify_one();
}

SpoutOutput::Status SpoutOutput::status() {
    const std::lock_guard lock(mutex_);
    return status_;
}

void SpoutOutput::run(HWND dispatch, UINT notice) {
    spoutDX sender;
    Frame frame;
    auto retry_at = std::chrono::steady_clock::time_point::min();
    while (true) {
        {
            std::unique_lock lock(mutex_);
            const auto ready = [this] { return dirty_ || stopping_; };
            if (std::chrono::steady_clock::now() < retry_at)
                changed_.wait_until(lock, retry_at, [this] { return stopping_; });
            else if (frame.width) changed_.wait_for(lock, std::chrono::milliseconds(250), ready);
            else changed_.wait(lock, ready);
            if (stopping_) return;
            if (dirty_) {
                std::swap(frame, pending_);
                dirty_ = false;
                lock.unlock();
                // Canvas ImageData is straight RGBA. OBS receives premultiplied RGBA.
                auto& pixels = frame.pixels;
                for (size_t i = 0; i < pixels.size(); i += 4) {
                    const unsigned alpha = pixels[i + 3];
                    for (size_t channel = 0; channel < 3; ++channel)
                        pixels[i + channel] = static_cast<BYTE>((pixels[i + channel] * alpha + 127) / 255);
                }
            }
        }
        if (!sender.IsInitialized()) {
            sender.SetSenderName("NowSub");
            sender.SetSenderFormat(DXGI_FORMAT_R8G8B8A8_UNORM);
        }
        // Repeat the current image at idle so a busy receiver can still acquire the last frame.
        const bool sent = sender.SendImage(frame.pixels.data(), frame.width, frame.height);
        const std::string name = sent ? sender.GetName() : "";
        if (!sent) {
            sender.ReleaseSender();
            retry_at = std::chrono::steady_clock::now() + std::chrono::seconds(1);
        }
        bool notify;
        {
            const std::lock_guard lock(mutex_);
            notify = status_.name != name || status_.failed == sent;
            status_ = {name, !sent};
        }
        if (notify) PostMessageW(dispatch, notice, 0, 0);
    }
}
