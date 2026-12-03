#!/usr/bin/env python3
"""Compile the real CUDA context with a fake driver; never access the host GPU."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent
NATIVE = ROOT / "sion-gpui/vendor/webrtc-sys"
CUDA_HEADER = r"""
#pragma once
typedef int CUdevice;
typedef struct CUctx_st* CUcontext;
typedef enum { CUDA_SUCCESS = 0, CUDA_ERROR_OUT_OF_MEMORY = 2 } CUresult;
extern "C" {
CUresult cuGetErrorName(CUresult, const char**);
CUresult cuDriverGetVersion(int*);
CUresult cuInit(unsigned);
CUresult cuDeviceGetCount(int*);
CUresult cuDeviceGet(CUdevice*, int);
CUresult cuDeviceGetName(char*, int, CUdevice);
#if CUDA_VERSION >= 13000
CUresult cuCtxCreate(CUcontext*, void*, unsigned, CUdevice);
#else
CUresult cuCtxCreate(CUcontext*, unsigned, CUdevice);
#endif
CUresult cuCtxGetCurrent(CUcontext*);
CUresult cuCtxSetCurrent(CUcontext);
CUresult cuCtxDestroy(CUcontext);
}
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=NATIVE / "src/nvidia/cuda_context.cpp")
    args = parser.parse_args()
    # vendor/ n'est pas suivi : webrtc-sys est généré depuis crates.io + vendor-patches/.
    subprocess.run(["python3", str(ROOT / "build-scripts/vendor-patches.py"), "ensure"], check=True)
    compiler = shutil.which(os.environ.get("CXX", "c++"))
    if not compiler:
        parser.error("A C++ compiler is required")
    with tempfile.TemporaryDirectory(prefix="sion-cuda-test-") as tmp:
        root = Path(tmp)
        (root / "rtc_base").mkdir()
        (root / "cuda.h").write_text(CUDA_HEADER)
        (root / "rtc_base/checks.h").write_text("#include <cassert>\n#define RTC_DCHECK(x) assert(x)\n")
        (root / "rtc_base/logging.h").write_text("#include <sstream>\n#define RTC_LOG(level) std::ostringstream()\n")
        # load_cuda_modules() must find a library, but all CUDA calls are
        # supplied by the executable above. This library has no driver code.
        (root / "driver.cc").write_text('extern "C" int sion_fake_cuda() { return 0; }\n')
        subprocess.run([compiler, "-shared", "-fPIC", str(root / "driver.cc"),
                        "-o", str(root / "libcuda.so.1")], check=True)
        environment = dict(os.environ, LD_LIBRARY_PATH=str(root))
        for version in (12000, 13000):
            binary = root / f"cuda-context-{version}"
            subprocess.run([compiler, "-std=c++17", "-Wall", "-Wextra", "-Werror=return-type",
                            f"-DCUDA_VERSION={version}", "-I", str(root),
                            "-I", str(NATIVE / "src/nvidia"), str(args.source.resolve()),
                            str(NATIVE / "test/cuda_context_test.cc"), "-pthread", "-ldl",
                            "-o", str(binary)], check=True)
            subprocess.run([str(binary)], env=environment, check=True)


if __name__ == "__main__":
    main()
