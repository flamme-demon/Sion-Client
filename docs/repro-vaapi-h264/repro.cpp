// Isolated reproducer for the Sion VAAPI H264 encoder.
// Encodes synthetic I420 frames through the exact vendored wrapper, one case
// per process (the wrapper can abort inside Mesa).
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

#include <va/va.h>

#include "vaapi_h264_encoder_wrapper.h"

static void fill_i420(int w, int h, std::vector<uint8_t>& y,
                      std::vector<uint8_t>& u, std::vector<uint8_t>& v,
                      int frame) {
  y.resize(static_cast<size_t>(w) * h);
  u.resize(static_cast<size_t>(w) * h / 4);
  v.resize(static_cast<size_t>(w) * h / 4);
  for (int row = 0; row < h; ++row)
    for (int col = 0; col < w; ++col)
      y[static_cast<size_t>(row) * w + col] =
          static_cast<uint8_t>((col * 3 + row * 5 + frame * 7) & 0xff);
  for (size_t i = 0; i < u.size(); ++i) {
    u[i] = static_cast<uint8_t>((i * 11 + frame) & 0xff);
    v[i] = static_cast<uint8_t>((i * 13 + frame * 3) & 0xff);
  }
}

static bool run_case(int w, int h, int fps, int bitrate, int frames,
                     VAProfile profile) {
  livekit_ffi::VaapiH264EncoderWrapper encoder;
  const int key_interval = fps > 0 ? fps * 5 : 60;
  if (!encoder.Initialize(w, h, bitrate, key_interval, key_interval, 1, fps,
                          profile, VA_RC_CBR)) {
    std::fprintf(stderr, "Initialize(%dx%d) failed\n", w, h);
    return false;
  }
  std::vector<uint8_t> y, u, v, out;
  size_t total = 0;
  for (int frame = 0; frame < frames; ++frame) {
    fill_i420(w, h, y, u, v, frame);
    out.clear();
    if (!encoder.Encode(VA_FOURCC_I420, y.data(), u.data(), v.data(),
                        frame == 0, out)) {
      std::fprintf(stderr, "Encode frame %d failed\n", frame);
      return false;
    }
    total += out.size();
    if (frame == 0)
      std::fprintf(stderr, "first encoded frame: %zu bytes\n", out.size());
  }
  std::fprintf(stderr, "OK %dx%d frames=%d bytes=%zu\n", w, h, frames, total);
  return true;
}

int main(int argc, char** argv) {
  if (argc < 2) {
    std::fprintf(stderr,
                 "usage: %s WxH|seq [fps] [bitrate] [frames] [baseline|main|high]\n",
                 argv[0]);
    return 2;
  }
  const std::string spec = argv[1];
  const int fps = argc > 2 ? std::atoi(argv[2]) : 30;
  const int bitrate = argc > 3 ? std::atoi(argv[3]) : 16000000;
  const int frames = argc > 4 ? std::atoi(argv[4]) : 30;
  const std::string prof = argc > 5 ? argv[5] : "baseline";
  VAProfile profile = VAProfileH264ConstrainedBaseline;
  if (prof == "main")
    profile = VAProfileH264Main;
  else if (prof == "high")
    profile = VAProfileH264High;

  if (spec == "seq") {
    // Resolution changes on one encoder, as a share that resizes would do.
    const int sizes[][2] = {{2560, 720}, {2560, 1440}, {1920, 1080}, {2560, 720}};
    for (auto& s : sizes) {
      if (!run_case(s[0], s[1], fps, bitrate, frames, profile))
        return 1;
    }
    return 0;
  }
  int w = 0, h = 0;
  if (std::sscanf(spec.c_str(), "%dx%d", &w, &h) != 2 || w <= 0 || h <= 0) {
    std::fprintf(stderr, "bad size: %s\n", spec.c_str());
    return 2;
  }
  return run_case(w, h, fps, bitrate, frames, profile) ? 0 : 1;
}
