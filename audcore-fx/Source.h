#pragma once

#include "aud_io.h"
#include <array>
#include <string>

namespace nowsub {
class Source {
public:
    Source(const char* kind, const char* productVersion);
    ~Source();
    Source(const Source&) = delete;
    Source& operator=(const Source&) = delete;

    bool prepare(uint32_t rate, uint32_t channels);
    void close();
    // Both write paths only copy into the preallocated SDK ring.
    void write(const float* stereo, uint32_t frames);
    void write(const float* left, const float* right, uint32_t frames);
    const char* open() const noexcept;

private:
    static constexpr uint32_t packetFrames = 8192;
    std::string name_, alias_;
    aud_io_sender* sender_{};
    uint32_t channels_{};
    std::array<float, packetFrames * 2> samples_;
};
}
