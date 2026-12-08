#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include "screen_toast.h"
#include <algorithm>

namespace {
constexpr wchar_t ClassName[] = L"NowSub.ScreenToast";
constexpr UINT DurationMs = 8000;
constexpr UINT TimerId = 1;
constexpr UINT TextFlags = DT_WORDBREAK | DT_CENTER | DT_NOPREFIX | DT_EDITCONTROL;
}

ScreenToast::~ScreenToast() {
    if (window_) DestroyWindow(window_);
    if (font_) DeleteObject(font_);
}

void ScreenToast::show(HWND reference, const std::wstring& message) {
    if (message.empty()) return;
    if (window_ && IsWindowVisible(window_) && text_ == message && GetTickCount64() < expires_) return;

    MONITORINFO monitor{sizeof(monitor)};
    if (!GetMonitorInfoW(MonitorFromWindow(reference, MONITOR_DEFAULTTOPRIMARY), &monitor)) return;
    const auto& work = monitor.rcWork;
    if (!window_) {
        const auto instance = GetModuleHandleW(nullptr);
        WNDCLASSW type{};
        type.hInstance = instance;
        type.lpfnWndProc = process;
        type.lpszClassName = ClassName;
        if (!RegisterClassW(&type) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) return;
        window_ = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
            ClassName, L"", WS_POPUP, work.left, work.top, 1, 1, nullptr, nullptr, instance, this);
        if (!window_) return;
        SetLayeredWindowAttributes(window_, 0, 255, LWA_ALPHA);
    }

    // 在目标屏幕上取 DPI，切换显示器后重新衡量文字。
    SetWindowPos(window_, nullptr, work.left, work.top, 0, 0,
        SWP_NOZORDER | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOREDRAW);
    const auto dpi = std::max(96u, GetDpiForWindow(window_));
    const auto px = [dpi](int value) { return MulDiv(value, dpi, 96); };
    padding_ = px(12);
    const int margin = px(18);
    if (font_) DeleteObject(font_);
    font_ = CreateFontW(-px(15), 0, 0, 0, FW_NORMAL, FALSE, FALSE, FALSE,
        DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY, DEFAULT_PITCH, L"Microsoft YaHei UI");
    text_ = message;
    const int available = work.right - work.left - 2 * margin;
    if (available <= 2 * padding_) return;
    const int limit = std::min(available, px(520));
    RECT bounds{0, 0, limit - 2 * padding_, 0};
    if (auto dc = GetDC(window_)) {
        const auto previous = SelectObject(dc, font_ ? font_ : GetStockObject(DEFAULT_GUI_FONT));
        DrawTextW(dc, text_.c_str(), -1, &bounds, TextFlags | DT_CALCRECT);
        SelectObject(dc, previous);
        ReleaseDC(window_, dc);
    }
    const int width = std::min(limit, std::max(px(148), int(bounds.right) + 2 * padding_));
    const int height = std::clamp(int(bounds.bottom) + 2 * padding_, px(44), px(132));
    const int x = work.left + (work.right - work.left - width) / 2;
    const int y = std::max<int>(work.top, work.bottom - height - margin);
    if (auto mask = CreateRoundRectRgn(0, 0, width + 1, height + 1, px(18), px(18))) {
        if (!SetWindowRgn(window_, mask, FALSE)) DeleteObject(mask);
    }
    SetWindowTextW(window_, text_.c_str());
    // 用截止时间忽略上一条提示已经排队的计时消息。
    expires_ = GetTickCount64() + DurationMs;
    SetTimer(window_, TimerId, DurationMs, nullptr);
    SetWindowPos(window_, HWND_TOPMOST, x, y, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    InvalidateRect(window_, nullptr, FALSE);
}

LRESULT CALLBACK ScreenToast::process(HWND window, UINT message, WPARAM wparam, LPARAM lparam) {
    if (message == WM_NCCREATE) {
        const auto create = reinterpret_cast<const CREATESTRUCTW*>(lparam);
        SetWindowLongPtrW(window, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(create->lpCreateParams));
    }
    auto toast = reinterpret_cast<ScreenToast*>(GetWindowLongPtrW(window, GWLP_USERDATA));
    if (message == WM_NCHITTEST) return HTTRANSPARENT;
    if (message == WM_MOUSEACTIVATE) return MA_NOACTIVATE;
    if (toast && message == WM_TIMER && wparam == TimerId) {
        if (GetTickCount64() >= toast->expires_) {
            KillTimer(window, TimerId);
            ShowWindow(window, SW_HIDE);
        }
        return 0;
    }
    if (toast && message == WM_PAINT) {
        PAINTSTRUCT paint{};
        const auto dc = BeginPaint(window, &paint);
        RECT client{};
        GetClientRect(window, &client);
        SetDCBrushColor(dc, RGB(37, 42, 42));
        FillRect(dc, &client, static_cast<HBRUSH>(GetStockObject(DC_BRUSH)));
        InflateRect(&client, -toast->padding_, -toast->padding_);
        const auto previous = SelectObject(dc, toast->font_ ? toast->font_ : GetStockObject(DEFAULT_GUI_FONT));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, RGB(234, 246, 242));
        DrawTextW(dc, toast->text_.c_str(), -1, &client, TextFlags | DT_END_ELLIPSIS);
        SelectObject(dc, previous);
        EndPaint(window, &paint);
        return 0;
    }
    return DefWindowProcW(window, message, wparam, lparam);
}
