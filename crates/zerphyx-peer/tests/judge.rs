//! The judgement, on records as Windows would report them. Portable.

use zerphyx_peer::{
    ProcessRecord, Refusal, SERVICE_NAME, ServiceRecord, executable_name, is_local_system,
    judge_console, judge_service,
};

fn installed(pid: u32) -> ServiceRecord {
    ServiceRecord {
        pid,
        account: "LocalSystem".to_owned(),
        binary_path: r#""C:\Program Files\Zerphyx\zerphyxd.exe""#.to_owned(),
    }
}

#[test]
fn the_running_service_on_its_own_pipe_is_trusted() {
    assert_eq!(
        judge_service(4242, SERVICE_NAME, Some(&installed(4242))),
        Ok(())
    );
}

#[test]
fn a_squatter_while_the_service_is_stopped_is_refused() {
    assert_eq!(
        judge_service(4242, SERVICE_NAME, Some(&installed(0))),
        Err(Refusal::NotRunning {
            service: SERVICE_NAME.to_owned()
        })
    );
}

#[test]
fn a_squatter_with_no_service_installed_is_refused() {
    assert_eq!(
        judge_service(4242, SERVICE_NAME, None),
        Err(Refusal::NotInstalled {
            service: SERVICE_NAME.to_owned()
        })
    );
}

#[test]
fn another_process_serving_the_pipe_is_refused_even_while_the_service_runs() {
    // E.g. a test pipe name, or a name the service does not hold.
    assert_eq!(
        judge_service(4242, SERVICE_NAME, Some(&installed(1000))),
        Err(Refusal::OtherProcess {
            server_pid: 4242,
            service_pid: 1000
        })
    );
}

#[test]
fn no_server_pid_is_never_trusted() {
    assert_eq!(
        judge_service(0, SERVICE_NAME, Some(&installed(0))),
        Err(Refusal::NoServerPid)
    );
    let console = ProcessRecord {
        image: r"C:\zerphyxd.exe".to_owned(),
        elevated: true,
    };
    assert_eq!(judge_console(0, &console), Err(Refusal::NoServerPid));
}

#[test]
fn the_service_must_run_as_local_system() {
    let record = ServiceRecord {
        account: r"NT AUTHORITY\LocalService".to_owned(),
        ..installed(7)
    };
    assert!(matches!(
        judge_service(7, SERVICE_NAME, Some(&record)),
        Err(Refusal::WrongAccount { .. })
    ));
    for account in [
        "LocalSystem",
        "localsystem",
        r".\LocalSystem",
        r"NT AUTHORITY\SYSTEM",
    ] {
        assert!(is_local_system(account), "{account}");
    }
    for account in ["", "SYSTEM", r"NT AUTHORITY\NetworkService", r"HOST\alice"] {
        assert!(!is_local_system(account), "{account}");
    }
}

#[test]
fn the_service_must_be_zerphyxd() {
    let record = ServiceRecord {
        binary_path: r"C:\Windows\System32\svchost.exe -k netsvcs".to_owned(),
        ..installed(7)
    };
    assert!(matches!(
        judge_service(7, SERVICE_NAME, Some(&record)),
        Err(Refusal::WrongExecutable { .. })
    ));
}

#[test]
fn service_command_lines_resolve_as_the_scm_reads_them() {
    let cases = [
        (
            r#""C:\Program Files\Zerphyx\zerphyxd.exe""#,
            Some("zerphyxd.exe"),
        ),
        (
            r#""C:\Program Files\Zerphyx\zerphyxd.exe" --service"#,
            Some("zerphyxd.exe"),
        ),
        (
            r"C:\Program Files\Zerphyx\zerphyxd.exe",
            Some("zerphyxd.exe"),
        ),
        (
            r"C:\Program Files\Zerphyx\ZERPHYXD.EXE --x",
            Some("ZERPHYXD.EXE"),
        ),
        (r"C:\x\zerphyxd.exe.evil.exe", Some("zerphyxd.exe.evil.exe")),
        (r"C:\x\zerphyxd", Some("zerphyxd")),
        ("  zerphyxd.exe", Some("zerphyxd.exe")),
        (r#""C:\unterminated\zerphyxd.exe"#, None),
        (r#""C:\dir\""#, None),
        ("", None),
    ];
    for (line, name) in cases {
        assert_eq!(executable_name(line), name, "{line}");
    }
}

#[test]
fn a_console_server_must_be_an_elevated_zerphyxd() {
    let good = ProcessRecord {
        image: r"C:\src\Zerphyx\target\debug\zerphyxd.exe".to_owned(),
        elevated: true,
    };
    assert_eq!(judge_console(9, &good), Ok(()));

    let unelevated = ProcessRecord {
        elevated: false,
        ..good.clone()
    };
    assert_eq!(
        judge_console(9, &unelevated),
        Err(Refusal::NotElevated { pid: 9 })
    );

    for image in [
        r"C:\Users\eve\AppData\Local\Temp\squat.exe",
        r"C:\Users\eve\zerphyxd.exe.exe",
        r"C:\Program Files\zerphyxd.exe dir\x.exe",
    ] {
        let record = ProcessRecord {
            image: image.to_owned(),
            ..good.clone()
        };
        assert!(
            matches!(
                judge_console(9, &record),
                Err(Refusal::WrongExecutable { .. })
            ),
            "{image}"
        );
    }
}

#[test]
fn refusals_read_as_sentences() {
    let text = Refusal::NotRunning {
        service: SERVICE_NAME.to_owned(),
    }
    .to_string();
    assert_eq!(text, "the Zerphyx service is not running");
}
