#pragma once

#include <windows.h>
#include <condition_variable>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

class SpoutOutput {
public:
    struct Status {
        std::string name;
        bool failed{};
    };

    SpoutOutput(HWND dispatch, UINT notice);
    ~SpoutOutput();
    void submit(const BYTE* straight_rgba, unsigned width, unsigned height);
    Status status();

private:
    void run(HWND dispatch, UINT notice);

    struct Frame {
        std::vector<BYTE> pixels;
        unsigned width{}, height{};
    };
    std::mutex mutex_;
    std::condition_variable changed_;
    Frame pending_;
    Status status_;
    bool dirty_{}, stopping_{};
    std::thread worker_;
};
