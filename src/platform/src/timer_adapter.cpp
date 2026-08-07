#include "zerphyx/platform/timer_adapter.hpp"

#include "zerphyx/platform/win32_util.hpp"

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <timeapi.h>

namespace zerphyx::platform {
namespace {

using core::ActionResult;

// The plan expresses the target in 100-nanosecond units (10000 == 1 ms),
// matching how the timer APIs are usually discussed. winmm wants whole
// milliseconds.
[[nodiscard]] std::uint32_t requested_period_ms(const core::Mutation& mutation) {
    if (const auto* hundred_ns = std::get_if<std::uint32_t>(&mutation.after)) {
        const std::uint32_t ms = *hundred_ns / 10000U;
        return ms == 0 ? 1U : ms;
    }
    return 1U;
}

}  // namespace

TimerAdapter::~TimerAdapter() {
    // Releasing on destruction matters: a timer period held by a process that
    // exits without calling timeEndPeriod is reclaimed by Windows anyway, but
    // a long-lived service that merely drops the adapter would otherwise keep
    // the system at high resolution for no reason.
    if (held_period_ms_ != 0) {
        timeEndPeriod(held_period_ms_);
        held_period_ms_ = 0;
    }
}

std::uint32_t TimerAdapter::minimum_period_ms() {
    TIMECAPS caps{};
    if (timeGetDevCaps(&caps, sizeof(caps)) != MMSYSERR_NOERROR) {
        return 0;
    }
    return caps.wPeriodMin;
}

ActionResult TimerAdapter::capture(core::Mutation& mutation) {
    // Windows exposes no documented way to read the current timer resolution.
    // It does not need one here: the period is per-process, so at capture time
    // this process holds exactly what it has requested -- which we know.
    //
    // `existed_before == false` when we hold nothing, which makes revert mean
    // "release", not "restore some previous value". That is the correct
    // semantic, and it is the same distinction the registry adapter relies on.
    if (held_period_ms_ == 0) {
        mutation.before = core::MutationValue{};
        mutation.existed_before = false;
    } else {
        mutation.before = held_period_ms_ * 10000U;
        mutation.existed_before = true;
    }

    const std::uint32_t minimum = minimum_period_ms();
    if (minimum == 0) {
        return ActionResult::fail("timer_capture", "timeGetDevCaps failed");
    }
    return ActionResult::ok("timer_capture",
                            "device minimum period is " + std::to_string(minimum) + " ms");
}

ActionResult TimerAdapter::apply(const core::Mutation& mutation) {
    const std::uint32_t wanted = requested_period_ms(mutation);

    const std::uint32_t minimum = minimum_period_ms();
    if (minimum != 0 && wanted < minimum) {
        return ActionResult::fail("timer_apply",
                                  "requested " + std::to_string(wanted) +
                                      " ms is below the device minimum of " +
                                      std::to_string(minimum) + " ms");
    }

    if (timeBeginPeriod(wanted) != TIMERR_NOERROR) {
        return ActionResult::fail("timer_apply",
                                  "timeBeginPeriod(" + std::to_string(wanted) + ") failed");
    }

    held_period_ms_ = wanted;
    return ActionResult::ok("timer_apply",
                            "timer period set to " + std::to_string(wanted) + " ms")
        .with_new(std::to_string(wanted));
}

ActionResult TimerAdapter::verify(const core::Mutation& mutation) {
    const std::uint32_t wanted = requested_period_ms(mutation);

    // There is no documented read-back for the effective resolution, so this
    // verifies what can honestly be verified: that this process is holding the
    // period it asked for. Reporting more certainty than that would be a lie.
    if (held_period_ms_ != wanted) {
        return ActionResult::fail("timer_verify",
                                  "expected to hold " + std::to_string(wanted) +
                                      " ms but hold " + std::to_string(held_period_ms_));
    }
    return ActionResult::ok("timer_verify",
                            "holding a " + std::to_string(wanted) + " ms timer period");
}

ActionResult TimerAdapter::revert(const core::Mutation& mutation) {
    if (held_period_ms_ == 0) {
        // Nothing held. This is the normal path after a crash: the process
        // that held the period is gone, and Windows already reclaimed it.
        return ActionResult::ok("timer_revert",
                                "no timer period held; nothing to release")
            .with_new("noop");
    }

    const std::uint32_t releasing = held_period_ms_;
    if (timeEndPeriod(releasing) != TIMERR_NOERROR) {
        return ActionResult::fail("timer_revert",
                                  "timeEndPeriod(" + std::to_string(releasing) +
                                      ") failed");
    }
    held_period_ms_ = 0;

    // If a period was held before this transaction, restore it.
    if (mutation.existed_before) {
        if (const auto* previous = std::get_if<std::uint32_t>(&mutation.before)) {
            const std::uint32_t previous_ms = *previous / 10000U;
            if (previous_ms != 0 && timeBeginPeriod(previous_ms) == TIMERR_NOERROR) {
                held_period_ms_ = previous_ms;
            }
        }
    }

    return ActionResult::ok("timer_revert",
                            "released " + std::to_string(releasing) + " ms timer period");
}

}  // namespace zerphyx::platform
