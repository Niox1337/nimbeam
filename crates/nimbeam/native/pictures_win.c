#define COBJMACROS
#define NOMINMAX
#include <windows.h>
#include <initguid.h>
#include <wincodec.h>
#include "pictures.h"

// Returns the Exif orientation, from 1 to 8.
static int orientation(IWICBitmapFrameDecode *frame) {
    IWICMetadataQueryReader *reader;
    if (FAILED(IWICBitmapFrameDecode_GetMetadataQueryReader(frame, &reader))) return 1;
    PROPVARIANT value;
    PropVariantInit(&value);
    int found = 1;
    if (SUCCEEDED(IWICMetadataQueryReader_GetMetadataByName(reader, L"System.Photo.Orientation", &value)) &&
        value.vt == VT_UI2 && value.uiVal >= 1 && value.uiVal <= 8) found = value.uiVal;
    PropVariantClear(&value);
    IWICMetadataQueryReader_Release(reader);
    return found;
}

static int decode(Canvas c, const uint8_t *bytes, size_t len, Placement *p) {
    if (memcmp(bytes, "\211PNG\r\n\032\n", 8) && memcmp(bytes, "\377\330\377", 3) &&
        memcmp(bytes, "GIF87a", 6) && memcmp(bytes, "GIF89a", 6) &&
        (memcmp(bytes, "RIFF", 4) || memcmp(bytes + 8, "WEBP", 4))) return 0;
    HRESULT init = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (FAILED(init) && init != RPC_E_CHANGED_MODE) return 0;
    IWICImagingFactory *factory = NULL;
    IWICStream *stream = NULL;
    IWICBitmapDecoder *decoder = NULL;
    IWICBitmapFrameDecode *frame = NULL;
    IWICBitmapScaler *scaler = NULL;
    IWICBitmap *bitmap = NULL;
    IWICBitmapFlipRotator *rotator = NULL, *flipper = NULL;
    IWICFormatConverter *converter = NULL;
    UINT w, h;
    int ok = 0;
    if (FAILED(CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER,
                                &IID_IWICImagingFactory, (void **)&factory)) ||
        FAILED(IWICImagingFactory_CreateStream(factory, &stream)) ||
        FAILED(IWICStream_InitializeFromMemory(stream, (BYTE *)bytes, (DWORD)len)) ||
        FAILED(IWICImagingFactory_CreateDecoderFromStream(factory, (IStream *)stream, NULL,
                                                         WICDecodeMetadataCacheOnDemand, &decoder)) ||
        FAILED(IWICBitmapDecoder_GetFrame(decoder, 0, &frame)) ||
        FAILED(IWICBitmapFrameDecode_GetSize(frame, &w, &h)) || !valid_size(w, h)) goto done;
    int turn = orientation(frame), across = turn >= 5;
    *p = across ? placement(c, h, w) : placement(c, w, h);
    if (FAILED(IWICImagingFactory_CreateBitmapScaler(factory, &scaler)) ||
        FAILED(IWICBitmapScaler_Initialize(scaler, (IWICBitmapSource *)frame, across ? p->h : p->w,
                                           across ? p->w : p->h, WICBitmapInterpolationModeFant))) goto done;
    IWICBitmapSource *source = (IWICBitmapSource *)scaler;
    if (turn > 1) {
        static const WICBitmapTransformOptions turns[] = {
            WICBitmapTransformRotate0, WICBitmapTransformRotate180,
            WICBitmapTransformRotate90, WICBitmapTransformRotate270};
        int flip = turn == 2 || turn == 4 || turn == 5 || turn == 7;
        // The rotation reads columns, which is slow without the pixels in memory.
        if (FAILED(IWICImagingFactory_CreateBitmapFromSource(factory, source, WICBitmapCacheOnLoad, &bitmap)) ||
            FAILED(IWICImagingFactory_CreateBitmapFlipRotator(factory, &rotator)) ||
            FAILED(IWICBitmapFlipRotator_Initialize(rotator, (IWICBitmapSource *)bitmap, turns[(turn - 1) / 2])) ||
            FAILED(IWICImagingFactory_CreateBitmapFlipRotator(factory, &flipper)) ||
            FAILED(IWICBitmapFlipRotator_Initialize(flipper, (IWICBitmapSource *)rotator,
                                                    flip ? WICBitmapTransformFlipHorizontal : WICBitmapTransformRotate0))) goto done;
        source = (IWICBitmapSource *)flipper;
    }
    if (FAILED(IWICImagingFactory_CreateFormatConverter(factory, &converter)) ||
        FAILED(IWICFormatConverter_Initialize(converter, source, &GUID_WICPixelFormat32bppPRGBA,
                                              WICBitmapDitherTypeNone, NULL, 0, WICBitmapPaletteTypeCustom))) goto done;
    WICRect rect = {p->x < 0 ? -p->x : 0, p->y < 0 ? -p->y : 0,
                    p->w < c.width ? p->w : c.width, p->h < c.height ? p->h : c.height};
    int start = (p->y > 0 ? p->y * c.width : 0) + (p->x > 0 ? p->x : 0);
    ok = SUCCEEDED(IWICFormatConverter_CopyPixels(converter, &rect, c.width * 4,
                                                 (c.width * c.height - start) * 4, c.pixels + start * 4));
done:
    if (converter) IWICFormatConverter_Release(converter);
    if (flipper) IWICBitmapFlipRotator_Release(flipper);
    if (rotator) IWICBitmapFlipRotator_Release(rotator);
    if (bitmap) IWICBitmap_Release(bitmap);
    if (scaler) IWICBitmapScaler_Release(scaler);
    if (frame) IWICBitmapFrameDecode_Release(frame);
    if (decoder) IWICBitmapDecoder_Release(decoder);
    if (stream) IWICStream_Release(stream);
    if (factory) IWICImagingFactory_Release(factory);
    if (SUCCEEDED(init)) CoUninitialize();
    return ok;
}
