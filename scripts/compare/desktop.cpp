// Optional x64 benchmark probe. Only a single pixel is copied to CPU memory.
#include <windows.h>
#include <d3d11.h>
#include <dxgi1_2.h>
#include <wrl/client.h>
#include <new>
#include <utility>

using Microsoft::WRL::ComPtr;

#define CHECK(call) do { HRESULT hr = (call); if (FAILED(hr)) return hr; } while (false)

struct Desktop {
    ComPtr<IDXGIOutputDuplication> output;
    ComPtr<ID3D11DeviceContext> context;
    ComPtr<ID3D11Texture2D> pixel;
    RECT bounds;
    bool acquired = false;

    HRESULT initialize(HMONITOR monitor) {
        ComPtr<ID3D11Device> device;
        CHECK(D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, 0, nullptr, 0,
            D3D11_SDK_VERSION, &device, nullptr, &context));
        ComPtr<IDXGIDevice> dxgi;
        CHECK(device.As(&dxgi));
        ComPtr<IDXGIAdapter> adapter;
        CHECK(dxgi->GetAdapter(&adapter));
        for (UINT i = 0; ; ++i) {
            ComPtr<IDXGIOutput> candidate;
            CHECK(adapter->EnumOutputs(i, &candidate));
            DXGI_OUTPUT_DESC desc;
            CHECK(candidate->GetDesc(&desc));
            if (desc.Monitor != monitor) continue;
            if (desc.Rotation != DXGI_MODE_ROTATION_IDENTITY) return E_NOTIMPL;
            bounds = desc.DesktopCoordinates;
            ComPtr<IDXGIOutput1> display;
            CHECK(candidate.As(&display));
            CHECK(display->DuplicateOutput(device.Get(), &output));
            break;
        }
        D3D11_TEXTURE2D_DESC texture = {
            1, 1, 1, 1, DXGI_FORMAT_B8G8R8A8_UNORM, {1, 0},
            D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ, 0
        };
        return device->CreateTexture2D(&texture, nullptr, &pixel);
    }
};

extern "C" __declspec(dllexport) HRESULT OpenDesktopProbe(HWND window, Desktop** result) {
    Desktop desktop;
    CHECK(desktop.initialize(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST)));
    *result = new (std::nothrow) Desktop(std::move(desktop));
    return *result ? S_OK : E_OUTOFMEMORY;
}

extern "C" __declspec(dllexport) void CloseDesktopProbe(Desktop* desktop) {
    if (desktop && desktop->acquired) desktop->output->ReleaseFrame();
    delete desktop;
}

extern "C" __declspec(dllexport) HRESULT SampleDesktopFrame(
    Desktop* desktop, POINT center, LONGLONG start, COLORREF* color, LONGLONG* timestamp, UINT* updates,
    LARGE_INTEGER* acquired
) {
    if (!PtInRect(&desktop->bounds, center)) return E_INVALIDARG;
    DXGI_OUTDUPL_FRAME_INFO info;
    ComPtr<IDXGIResource> resource;
    *timestamp = 0;
    // Let DXGI track dirty regions instead of copying updates while the reader waits.
    if (std::exchange(desktop->acquired, false)) CHECK(desktop->output->ReleaseFrame());
    const auto status = desktop->output->AcquireNextFrame(100, &info, &resource);
    QueryPerformanceCounter(acquired);
    if (status == DXGI_ERROR_WAIT_TIMEOUT) return S_FALSE;
    CHECK(status);
    desktop->acquired = true;

    // A queued image from before this key cannot be its response. Avoid a
    // synchronous GPU readback while the terminal is processing the key.
    *timestamp = info.LastPresentTime.QuadPart;
    if (*timestamp <= start) return S_FALSE;
    ComPtr<ID3D11Texture2D> texture;
    CHECK(resource.As(&texture));
    const UINT x = center.x - desktop->bounds.left;
    const UINT y = center.y - desktop->bounds.top;
    const D3D11_BOX box{x, y, 0, x + 1, y + 1, 1};
    auto& context = desktop->context;
    auto staging = desktop->pixel.Get();
    context->CopySubresourceRegion(staging, 0, 0, 0, 0, texture.Get(), 0, &box);
    D3D11_MAPPED_SUBRESOURCE mapped;
    CHECK(context->Map(staging, 0, D3D11_MAP_READ, 0, &mapped));
    auto p = static_cast<const BYTE*>(mapped.pData);
    *color = RGB(p[2], p[1], p[0]);
    context->Unmap(staging, 0);
    *updates = info.AccumulatedFrames;
    return S_OK;
}
