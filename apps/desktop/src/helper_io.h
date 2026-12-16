// Shared bounds for the one-shot and streaming image helpers.
#pragma once
#ifdef _WIN32
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <fcntl.h>
#include <io.h>
#include <cstdio>

static inline bool binaryPipes() {
    return _setmode(_fileno(stdin), _O_BINARY) != -1 &&
           _setmode(_fileno(stdout), _O_BINARY) != -1;
}

#ifndef HANNI_LAYOUT
static bool limitMemory(size_t bytes) {
    // Keep the job handle alive until this short-lived helper exits.
    HANDLE job = CreateJobObjectW(nullptr, nullptr);
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits{};
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    limits.ProcessMemoryLimit = bytes;
    return binaryPipes() && job &&
           SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits, sizeof limits) &&
           AssignProcessToJobObject(job, GetCurrentProcess());
}
static void deadline(unsigned seconds) {
    static HANDLE timer = nullptr;
    if (timer) {
        if (!DeleteTimerQueueTimer(nullptr, timer, INVALID_HANDLE_VALUE))
            ExitProcess(1);
        timer = nullptr;
    }
    if (seconds && !CreateTimerQueueTimer(&timer, nullptr,
        [](void *, BOOLEAN) { TerminateProcess(GetCurrentProcess(), 1); },
        nullptr, seconds * 1000, 0, WT_EXECUTEONLYONCE))
        ExitProcess(1);
}
#endif
#else
#include <unistd.h>
#ifndef HANNI_LAYOUT
#include <sys/resource.h>
static bool limitMemory(rlim_t bytes) {
    rlimit limit{bytes, bytes};
    return setrlimit(RLIMIT_AS, &limit) == 0;
}
static void deadline(unsigned seconds) { alarm(seconds); }
#endif
#endif