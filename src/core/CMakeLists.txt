# zerphyx-core -- domain + application.
#
# This target links NOTHING. Not Win32, not Qt, not a logging library. The
# root CMakeLists asserts that after configuration, so the dependency rule
# from ARCHITECTURE.md is enforced by the build rather than by review.

add_library(zerphyx-core STATIC
    src/domain.cpp
    src/journal_codec.cpp
    src/policy_engine.cpp
    src/safety_validator.cpp
    src/transaction.cpp
    src/recovery_manager.cpp
    src/use_cases.cpp
)

target_include_directories(zerphyx-core PUBLIC
    $<BUILD_INTERFACE:${CMAKE_CURRENT_SOURCE_DIR}/include>
)

target_compile_features(zerphyx-core PUBLIC cxx_std_20)

zerphyx_set_warnings(zerphyx-core)

# Deliberately absent: target_link_libraries(). See the guard in the root
# CMakeLists.txt -- adding a link dependency here is a reviewable change,
# not an accident.
