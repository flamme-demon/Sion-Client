// Copyright 2026 Sion contributors.
// SPDX-License-Identifier: Apache-2.0
// Compile with build-scripts/check-cuda-context.py: no real CUDA driver or GPU.
#include "cuda_context.h"

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <set>

namespace {
const char* failure = "";
std::set<CUcontext> live;
CUcontext current = nullptr;
int created = 0;
int destroyed = 0;
int contexts[2048];
bool Fails(const char* call) { return std::strcmp(failure, call) == 0; }
void Expect(bool condition, const char* message) {
  if (!condition) {
    std::fprintf(stderr, "FAIL (%s): %s\n", failure, message);
    std::exit(1);
  }
}
}  // namespace

extern "C" {
CUresult cuGetErrorName(CUresult, const char** name) {
  *name = "CUDA_ERROR_OUT_OF_MEMORY";
  return CUDA_SUCCESS;
}
CUresult cuDriverGetVersion(int* version) {
  *version = 13000;
  return Fails("version") ? CUDA_ERROR_OUT_OF_MEMORY : CUDA_SUCCESS;
}
CUresult cuInit(unsigned) {
  return Fails("init") ? CUDA_ERROR_OUT_OF_MEMORY : CUDA_SUCCESS;
}
CUresult cuDeviceGetCount(int* count) {
  *count = 1;
  return Fails("count") ? CUDA_ERROR_OUT_OF_MEMORY : CUDA_SUCCESS;
}
CUresult cuDeviceGet(CUdevice* device, int) {
  *device = 0;
  return Fails("device") ? CUDA_ERROR_OUT_OF_MEMORY : CUDA_SUCCESS;
}
CUresult cuDeviceGetName(char* name, int length, CUdevice) {
  std::snprintf(name, length, "Fake GPU");
  return Fails("name") ? CUDA_ERROR_OUT_OF_MEMORY : CUDA_SUCCESS;
}
#if CUDA_VERSION >= 13000
CUresult cuCtxCreate(CUcontext* context, void*, unsigned, CUdevice) {
#else
CUresult cuCtxCreate(CUcontext* context, unsigned, CUdevice) {
#endif
  if (Fails("create")) return CUDA_ERROR_OUT_OF_MEMORY;
  if (Fails("null-context")) { *context = nullptr; return CUDA_SUCCESS; }
  Expect(created < 2048, "bounded test handles");
  *context = reinterpret_cast<CUcontext>(&contexts[created++]);
  live.insert(*context);
  current = *context;
  return CUDA_SUCCESS;
}
CUresult cuCtxGetCurrent(CUcontext* context) {
  *context = current;
  return CUDA_SUCCESS;
}
CUresult cuCtxSetCurrent(CUcontext context) {
  Expect(live.count(context) == 1, "never bind an invalid context");
  current = context;
  return CUDA_SUCCESS;
}
CUresult cuCtxDestroy(CUcontext context) {
  Expect(live.erase(context) == 1, "each native handle is destroyed once");
  if (current == context) current = nullptr;
  ++destroyed;
  return CUDA_SUCCESS;
}
}  // extern "C"

int main() {
  auto* context = livekit_ffi::CudaContext::GetInstance();
  // The first case is the exact error recorded before Picsou's process stops.
  for (const char* stage : {"create", "version", "device", "name", "init",
                            "count", "null-context"}) {
    for (int cycle = 0; cycle < 100; ++cycle) {
      failure = stage;
      if (Fails("version") || Fails("init") || Fails("count"))
        Expect(!livekit_ffi::CudaContext::IsAvailable(), "failed availability probe");
      const int before = created;
      Expect(!context->Initialize(), "failed initialization must return false");
      Expect(!context->IsInitialized(), "no initialized state after failure");
      context->Shutdown();
      context->Shutdown();
      Expect(live.empty() && created == before, "failed attempt owns no handle");

      failure = "";
      Expect(livekit_ffi::CudaContext::IsAvailable(), "probe can recover");
      Expect(context->Initialize(), "retry after failure can acquire context");
      const CUcontext handle = context->GetContext();
      Expect(live.count(handle) == 1, "usable context after success");
      Expect(context->Initialize(), "second factory shares context");
      Expect(created == before + 1 && live.size() == 1, "one native context for two owners");
      context->Shutdown();
      Expect(context->IsInitialized() && live.count(handle) == 1,
             "first factory shutdown preserves the other owner");
      current = nullptr;
      Expect(context->GetContext() == handle, "remaining owner can rebind context");
      context->Shutdown();
      context->Shutdown();
      Expect(!context->IsInitialized() && live.empty(), "last owner releases native handle");
      Expect(created == destroyed, "native handle count returns to baseline");
    }
  }
  std::printf("CUDA %d: 700 failure/retry/shared-owner/teardown cycles passed\n", CUDA_VERSION);
}
