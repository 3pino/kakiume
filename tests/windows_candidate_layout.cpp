#include "../adapters/windows/candidate_window.h"
#include <cassert>
#include <cstdio>
#include <string>
#include <vector>

static std::vector<DWORD> pixels(HDC dc, HBITMAP bitmap, SIZE size) {
    BITMAPINFO info{};
    info.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    info.bmiHeader.biWidth = size.cx;
    info.bmiHeader.biHeight = -size.cy;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    std::vector<DWORD> result(size.cx * size.cy);
    assert(GetDIBits(dc, bitmap, 0, size.cy, result.data(), &info, DIB_RGB_COLORS) == size.cy);
    return result;
}

int main() {
    HDC dc = CreateCompatibleDC(nullptr);
    assert(dc);
    for (UINT dpi : {96u, 144u, 192u}) {
        HFONT font = kakiume_candidate_font(dpi);
        assert(font);
        HGDIOBJ old = SelectObject(dc, font);
        TEXTMETRICW metrics{};
        assert(GetTextMetricsW(dc, &metrics));
        SelectObject(dc, old);
        for (int count : {1, 3, 9}) {
            std::wstring text;
            for (int i = 0; i < count; ++i) {
                if (i) text += L"\r\n";
                text += L"  橋を渡る & 漢字";
            }
            SIZE size = kakiume_candidate_extent(dc, font, text.c_str(), dpi);
            assert(size.cy >= count * metrics.tmHeight);
            assert(size.cx > 0);
        }
        DeleteObject(font);
    }
    DeleteDC(dc);
    HDC screen = GetDC(nullptr); assert(screen);
    for (UINT dpi : {96u,144u,192u}) {
        HFONT font = kakiume_candidate_font(dpi); assert(font);
        SIZE a{},b{},repeat{};
        HBITMAP first = kakiume_candidate_bitmap(screen,font,L"> 幹事が\r\n  漢字が\r\n  監事が",dpi,a);
        HBITMAP second = kakiume_candidate_bitmap(screen,font,L"> 漢字が\r\n  幹事が\r\n  感じが",dpi,b);
        HBITMAP again = kakiume_candidate_bitmap(screen,font,L"> 漢字が\r\n  幹事が\r\n  感じが",dpi,repeat);
        assert(first && second && again);
        assert(b.cx == repeat.cx && b.cy == repeat.cy);
        assert(pixels(screen,second,b) == pixels(screen,again,repeat));
        assert(a.cx != b.cx || a.cy != b.cy || pixels(screen,first,a) != pixels(screen,second,b));
        KakiumeCandidateFrame frame{L"漢字が",POINT{10,20},font,dpi,GetSysColor(COLOR_WINDOW),GetSysColor(COLOR_WINDOWTEXT)};
        assert(frame.matches(L"漢字が",font,dpi,POINT{10,20}));
        assert(!frame.matches(L"幹事が",font,dpi,POINT{10,20}));
        assert(!frame.matches(L"漢字が",font,dpi+1,POINT{10,20}));
        assert(!frame.matches(L"漢字が",font,dpi,POINT{10,21}));
        DeleteObject(first); DeleteObject(second); DeleteObject(again); DeleteObject(font);
    }
    HFONT font = kakiume_candidate_font(96); assert(font);
    SIZE oversized{};
    assert(!kakiume_candidate_bitmap(screen,font,std::wstring(1000000,L'x').c_str(),96,oversized));
    DeleteObject(font);
    ReleaseDC(nullptr,screen);
    // Test lifecycle only: the popup stays hidden and cannot take focus.
    HINSTANCE module = GetModuleHandleW(nullptr);
    HWND window = kakiume_candidate_window(module); assert(window);
    assert(!IsWindowVisible(window));
    assert((GetWindowLongPtrW(window,GWL_EXSTYLE) & (WS_EX_LAYERED|WS_EX_NOACTIVATE)) == (WS_EX_LAYERED|WS_EX_NOACTIVATE));
    HFONT face = kakiume_candidate_font(96); assert(face);
    KakiumeCandidateFrame frame;
    assert(kakiume_present_candidates(window,face,96,POINT{-30000,-30000},L"> 幹事が\r\n  漢字が\r\n  監事が",frame,false));
    assert(!IsWindowVisible(window));
    assert(kakiume_present_candidates(window,face,96,POINT{-30000,-30000},L"> 漢字が\r\n  幹事が\r\n  感じが",frame,false));
    assert(!IsWindowVisible(window));
    assert(frame.text == L"> 漢字が\r\n  幹事が\r\n  感じが");
    wchar_t caption[128]{};
    GetWindowTextW(window,caption,128);
    assert(frame.text == caption);
    DeleteObject(face);
    kakiume_destroy_candidate_window(window,module);
    assert(!IsWindow(window));
    // Placement: under the focused clause, above it near the bottom of the
    // work area, and pulled back inside at the right edge.
    RECT work{0, 0, 1000, 800};
    SIZE list{200, 150};
    POINT at = kakiume_candidate_position(RECT{300, 100, 340, 120}, list, work, 2);
    assert(at.x == 300 && at.y == 122);
    at = kakiume_candidate_position(RECT{300, 700, 340, 720}, list, work, 2);
    assert(at.x == 300 && at.y == 700 - 2 - 150);
    at = kakiume_candidate_position(RECT{950, 100, 990, 120}, list, work, 2);
    assert(at.x == 800 && at.y == 122);
    at = kakiume_candidate_position(RECT{10, 60, 40, 780}, list, work, 2); // Fits neither side.
    assert(at.x == 10 && at.y == 800 - 150);
    std::puts("PASS: candidate DPI layout, placement, complete-frame rendering, unchanged-frame cache and hidden popup lifecycle");
}
