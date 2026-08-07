# Warning configuration shared by every Zerphyx target.
#
# Warnings are errors. A warning that is allowed to persist stops being
# read, and this codebase mutates the operating system for a living.

function(zerphyx_set_warnings target)
    if(MSVC)
        target_compile_options(${target} PRIVATE
            /W4
            /WX
            /permissive-        # conformance mode
            /Zc:__cplusplus     # report the real __cplusplus value
            /Zc:preprocessor    # conforming preprocessor
            /utf-8              # source and execution charset
        )
    else()
        # The core is also built with GCC/Clang in CI. That is not incidental:
        # if it compiles on Linux, it genuinely has no Win32 dependency.
        target_compile_options(${target} PRIVATE
            -Wall
            -Wextra
            -Wpedantic
            -Werror
            -Wconversion
            -Wshadow
            -Wnon-virtual-dtor
            -Wold-style-cast
        )
    endif()
endfunction()
