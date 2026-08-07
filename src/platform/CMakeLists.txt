# zerphyx-platform -- Win32 implementations of the domain ports.
#
# The only layer that includes <windows.h>. It depends on zerphyx-core to
# implement its ports; never the reverse.

add_library(zerphyx-platform STATIC
    src/file_journal.cpp
    src/power_adapter.cpp
    src/process_adapter.cpp
    src/registry_adapter.cpp
    src/service_adapter.cpp
    src/timer_adapter.cpp
    src/win32_util.cpp
)

target_include_directories(zerphyx-platform PUBLIC
    $<BUILD_INTERFACE:${CMAKE_CURRENT_SOURCE_DIR}/include>
)

target_compile_features(zerphyx-platform PUBLIC cxx_std_20)

target_link_libraries(zerphyx-platform
    PUBLIC
        zerphyx-core
    PRIVATE
        powrprof   # PowerGetActiveScheme / PowerSetActiveScheme
        winmm      # timeBeginPeriod / timeEndPeriod / timeGetDevCaps
        advapi32   # registry
        shell32    # SHGetKnownFolderPath
        ole32      # CoTaskMemFree
)

target_compile_definitions(zerphyx-platform PRIVATE
    WIN32_LEAN_AND_MEAN
    NOMINMAX
    UNICODE
    _UNICODE
)

zerphyx_set_warnings(zerphyx-platform)
