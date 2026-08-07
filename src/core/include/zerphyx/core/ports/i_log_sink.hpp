// Structured logging contract.
//
// The domain knows nothing about files, the Event Log or formatting -- only
// this. Mutation logging flows through the journal, so a log line and a
// journal record can never disagree.
#pragma once

#include <string>

namespace zerphyx::core {

enum class LogLevel { Debug, Info, Warning, Error };

class ILogSink {
public:
    virtual ~ILogSink() = default;

    ILogSink() = default;
    ILogSink(const ILogSink&) = delete;
    ILogSink& operator=(const ILogSink&) = delete;
    ILogSink(ILogSink&&) = delete;
    ILogSink& operator=(ILogSink&&) = delete;

    virtual void log(LogLevel level, const std::string& message) = 0;

    void debug(const std::string& message) { log(LogLevel::Debug, message); }
    void info(const std::string& message) { log(LogLevel::Info, message); }
    void warning(const std::string& message) { log(LogLevel::Warning, message); }
    void error(const std::string& message) { log(LogLevel::Error, message); }
};

// Inert sink. Lets the domain be constructed with no infrastructure at all.
class NullLogSink final : public ILogSink {
public:
    void log(LogLevel, const std::string&) override {}
};

}  // namespace zerphyx::core
