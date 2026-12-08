#pragma once

#include <windows.h>
#include <string>

class ScreenToast {
public:
    ~ScreenToast();
    void show(HWND reference, const std::wstring& message);

private:
    static LRESULT CALLBACK process(HWND, UINT, WPARAM, LPARAM);
    HWND window_{};
    HFONT font_{};
    std::wstring text_;
    ULONGLONG expires_{};
    int padding_{};
};
