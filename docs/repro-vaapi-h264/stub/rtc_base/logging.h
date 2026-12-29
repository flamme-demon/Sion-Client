#ifndef RTC_BASE_LOGGING_H_
#define RTC_BASE_LOGGING_H_
// Minimal stand-in for rtc_base/logging.h so the vendored VAAPI wrapper can be
// compiled and exercised outside libwebrtc. Messages go to stderr.
#include <iostream>
namespace rtc {
enum LoggingSeverity { LS_VERBOSE, LS_INFO, LS_WARNING, LS_ERROR };
}
#define RTC_LOG(sev) std::cerr
#endif
