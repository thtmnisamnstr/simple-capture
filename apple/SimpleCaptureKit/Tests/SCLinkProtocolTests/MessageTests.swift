import Foundation
import SCLinkProtocol
import XCTest

final class MessageTests: XCTestCase {
    static let key = Data(0..<32)
    static let sha = String(repeating: "a", count: 64)
    static let token = "0123456789abcdef0123456789abcdef"

    /// Every G.5 message with the exact bytes it encodes to.
    static let golden: [(Message, String)] = [
        (
            .hello(Hello(id: 1, app: "simple-capture 0.9.0")),
            #"{"app":"simple-capture 0.9.0","id":1,"proto":[1],"role":"mac","t":"hello"}"#
        ),
        (
            .helloOK(HelloOK(re: 1, deviceID: "0123abcd", deviceName: "Test iPhone", model: "iPhone18,1", app: "simple-capture 0.1.0")),
            #"{"app":"simple-capture 0.1.0","device_id":"0123abcd","device_name":"Test iPhone","features":[],"max_chunk":262144,"model":"iPhone18,1","proto":1,"re":1,"t":"hello_ok"}"#
        ),
        (.list(ListRequest(id: 2)), #"{"id":2,"t":"list"}"#),
        (
            .listOK(ListOK(re: 2, projects: [
                ProjectSummary(
                    id: "p1", name: "2026-12-01 10.00.00.sc", title: "Walkthrough", createdAt: "2026-12-01T10:00:00Z",
                    durationNs: 2_000_000_000, bytes: 4096, rev: sha, state: .ready, poster: PosterInfo(bytes: 900, sha256: sha)),
                ProjectSummary(
                    id: "p2", name: "b.sc", title: "", createdAt: "2026-12-01T11:00:00Z", durationNs: 0, bytes: 0, rev: nil,
                    state: .recording, poster: nil),
            ])),
            #"{"projects":[{"bytes":4096,"created_at":"2026-12-01T10:00:00Z","duration_ns":2000000000,"id":"p1","name":"2026-12-01 10.00.00.sc","poster":{"bytes":900,"sha256":"\#(sha)"},"rev":"\#(sha)","state":"ready","title":"Walkthrough"},{"bytes":0,"created_at":"2026-12-01T11:00:00Z","duration_ns":0,"id":"p2","name":"b.sc","poster":null,"rev":null,"state":"recording","title":""}],"re":2,"t":"list_ok"}"#
        ),
        (.manifest(ManifestRequest(id: 3, project: "p1")), #"{"id":3,"project":"p1","t":"manifest"}"#),
        (
            .manifestOK(ManifestOK(re: 3, project: "p1", rev: sha, totalBytes: 30, files: [
                FileEntry(path: "tracks/screen.mp4", bytes: 20, sha256: sha),
                FileEntry(path: "project.json", bytes: 10, sha256: sha),
            ])),
            #"{"files":[{"bytes":20,"path":"tracks/screen.mp4","sha256":"\#(sha)"},{"bytes":10,"path":"project.json","sha256":"\#(sha)"}],"project":"p1","re":3,"rev":"\#(sha)","t":"manifest_ok","total_bytes":30}"#
        ),
        (
            .get(GetRequest(id: 4, project: "p1", rev: sha, path: "tracks/screen.mp4", offset: 8)),
            #"{"id":4,"offset":8,"path":"tracks/screen.mp4","project":"p1","rev":"\#(sha)","t":"get"}"#
        ),
        (.getOK(GetOK(re: 4, bytes: 20, offset: 8)), #"{"bytes":20,"offset":8,"re":4,"t":"get_ok"}"#),
        (.getEnd(GetEnd(re: 4, sha256: sha)), #"{"re":4,"sha256":"\#(sha)","t":"get_end"}"#),
        (.done(DoneRequest(id: 5, project: "p1", rev: sha)), #"{"id":5,"project":"p1","rev":"\#(sha)","t":"done"}"#),
        (.doneOK(DoneOK(re: 5)), #"{"re":5,"t":"done_ok"}"#),
        (.ping(Ping(id: 6)), #"{"id":6,"t":"ping"}"#),
        (.pong(Pong(re: 6)), #"{"re":6,"t":"pong"}"#),
        (
            .pair(PairRequest(id: 7, macID: "89abcdef", macName: "Ada’s Mac mini")),
            #"{"id":7,"mac_id":"89abcdef","mac_name":"Ada’s Mac mini","t":"pair"}"#
        ),
        (
            .pairOK(PairOK(re: 7, deviceID: "0123abcd", deviceName: "Test iPhone", model: "iPhone18,1", key: key)),
            #"{"device_id":"0123abcd","device_name":"Test iPhone","key":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=","model":"iPhone18,1","re":7,"t":"pair_ok"}"#
        ),
        (.pairDone(PairDone()), #"{"t":"pair_done"}"#),
        (.bye(Bye(reason: .background)), #"{"reason":"background","t":"bye"}"#),
        (.bye(Bye(reason: .done)), #"{"reason":"done","t":"bye"}"#),
        (.bye(Bye(reason: .user)), #"{"reason":"user","t":"bye"}"#),
        (
            .error(ErrorMessage(re: 4, code: .changed, message: "the project changed")),
            #"{"code":"changed","message":"the project changed","re":4,"t":"error"}"#
        ),
        (
            .error(ErrorMessage(re: 1, code: .versionUnsupported, message: "proto", min: 1, max: 1)),
            #"{"code":"version_unsupported","max":1,"message":"proto","min":1,"re":1,"t":"error"}"#
        ),
        (.error(ErrorMessage(re: nil, code: .busy, message: "busy")), #"{"code":"busy","message":"busy","t":"error"}"#),
        (.exports(ExportsRequest(id: 8)), #"{"id":8,"t":"exports"}"#),
        (
            .exportsOK(ExportsOK(re: 8, exports: [
                ExportSummary(id: "Demo.mp4", name: "Demo.mp4", bytes: 1234, createdAt: "2026-12-03T09:00:00Z", kind: .video),
                ExportSummary(id: "Loop.gif", name: "Loop.gif", bytes: 99, createdAt: "2026-12-02T09:00:00Z", kind: .gif),
            ])),
            #"{"exports":[{"bytes":1234,"created_at":"2026-12-03T09:00:00Z","id":"Demo.mp4","kind":"video","name":"Demo.mp4"},{"bytes":99,"created_at":"2026-12-02T09:00:00Z","id":"Loop.gif","kind":"gif","name":"Loop.gif"}],"re":8,"t":"exports_ok"}"#
        ),
        (.getExport(GetExportRequest(id: 9, export: "Demo.mp4", offset: 0)), #"{"export":"Demo.mp4","id":9,"offset":0,"t":"get_export"}"#),
        (
            .putBegin(PutBegin(id: 10, kind: .project, name: "Take.sc", totalBytes: 30, files: [
                FileEntry(path: "tracks/screen.mp4", bytes: 20, sha256: sha), FileEntry(path: "project.json", bytes: 10, sha256: sha),
            ])),
            #"{"files":[{"bytes":20,"path":"tracks/screen.mp4","sha256":"\#(sha)"},{"bytes":10,"path":"project.json","sha256":"\#(sha)"}],"id":10,"kind":"project","name":"Take.sc","t":"put_begin","total_bytes":30}"#
        ),
        (
            .putBeginOK(PutBeginOK(re: 10, token: token, have: [PutHave(path: "tracks/screen.mp4", bytes: 8), PutHave(path: "project.json", bytes: 0)])),
            #"{"have":[{"bytes":8,"path":"tracks/screen.mp4"},{"bytes":0,"path":"project.json"}],"re":10,"t":"put_begin_ok","token":"\#(token)"}"#
        ),
        (
            .put(PutRequest(id: 11, token: token, path: "tracks/screen.mp4", offset: 8)),
            #"{"id":11,"offset":8,"path":"tracks/screen.mp4","t":"put","token":"\#(token)"}"#
        ),
        (.putOK(PutOK(re: 11)), #"{"re":11,"t":"put_ok"}"#),
        (.putEnd(PutEnd(id: 12, token: token, path: "tracks/screen.mp4")), #"{"id":12,"path":"tracks/screen.mp4","t":"put_end","token":"\#(token)"}"#),
        (.putEndOK(PutEndOK(re: 12)), #"{"re":12,"t":"put_end_ok"}"#),
        (.putCommit(PutCommit(id: 13, token: token)), #"{"id":13,"t":"put_commit","token":"\#(token)"}"#),
        (.putCommitOK(PutCommitOK(re: 13, name: "Take 2.sc", already: false)), #"{"already":false,"name":"Take 2.sc","re":13,"t":"put_commit_ok"}"#),
        (.putCancel(PutCancel(id: 14, token: token)), #"{"id":14,"t":"put_cancel","token":"\#(token)"}"#),
        (.putCancelOK(PutCancelOK(re: 14)), #"{"re":14,"t":"put_cancel_ok"}"#),
        (
            .putBegin(PutBegin(id: 15, kind: .export, name: "Demo.mp4", totalBytes: 20, files: [FileEntry(path: "Demo.mp4", bytes: 20, sha256: sha)])),
            #"{"files":[{"bytes":20,"path":"Demo.mp4","sha256":"\#(sha)"}],"id":15,"kind":"export","name":"Demo.mp4","t":"put_begin","total_bytes":20}"#
        ),
        // ADR-096: feature "send_back".
        (
            .putBegin(PutBegin(
                id: 16, kind: .project, name: "Take.sc", totalBytes: 10, files: [FileEntry(path: "project.json", bytes: 10, sha256: sha)],
                replaces: "p-42")),
            #"{"files":[{"bytes":10,"path":"project.json","sha256":"\#(sha)"}],"id":16,"kind":"project","name":"Take.sc","replaces":"p-42","t":"put_begin","total_bytes":10}"#
        ),
        (
            .putCommitOK(PutCommitOK(re: 17, name: "Take.sc", already: false, replaced: true, rev: sha)),
            #"{"already":false,"name":"Take.sc","re":17,"replaced":true,"rev":"\#(sha)","t":"put_commit_ok"}"#
        ),
        (
            .putCommitOK(PutCommitOK(re: 18, name: "Take 2.sc", already: false, kept: "changed")),
            #"{"already":false,"kept":"changed","name":"Take 2.sc","re":18,"t":"put_commit_ok"}"#
        ),
        // ADR-076: who the client is, roles, sealed pairing both ways.
        (
            .hello(Hello(id: 1, role: "mac", app: "sc-companion 1", deviceID: "89abcdef0011223344556677", deviceName: "Ada’s Mac", model: "Mac14,2")),
            #"{"app":"sc-companion 1","device_id":"89abcdef0011223344556677","device_name":"Ada’s Mac","id":1,"model":"Mac14,2","proto":[1],"role":"mac","t":"hello"}"#
        ),
        (
            .helloOK(HelloOK(re: 1, deviceID: "0123abcd", deviceName: "Test iPhone", model: "iPhone18,1", app: "simple-capture 0.1.0", role: "phone")),
            #"{"app":"simple-capture 0.1.0","device_id":"0123abcd","device_name":"Test iPhone","features":[],"max_chunk":262144,"model":"iPhone18,1","proto":1,"re":1,"role":"phone","t":"hello_ok"}"#
        ),
        (
            .pair(PairRequest(
                id: 7, macID: "89abcdef", macName: "Ada’s Mac", deviceID: "89abcdef0011223344556677", deviceName: "Ada’s Mac", model: "Mac14,2",
                role: "mac", epk: key)),
            #"{"device_id":"89abcdef0011223344556677","device_name":"Ada’s Mac","epk":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=","id":7,"mac_id":"89abcdef","mac_name":"Ada’s Mac","model":"Mac14,2","role":"mac","t":"pair"}"#
        ),
        (
            .pairOK(PairOK(
                re: 7, deviceID: "0123abcd", deviceName: "Test iPhone", model: "iPhone18,1", key: nil, role: "phone", epk: key,
                sealed: Data([1, 2, 3]), confirm: Data([4, 5]))),
            #"{"confirm":"BAU=","device_id":"0123abcd","device_name":"Test iPhone","epk":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=","model":"iPhone18,1","re":7,"role":"phone","sealed":"AQID","t":"pair_ok"}"#
        ),
        (.pairKey(PairKey(id: 8, sealed: Data([1, 2, 3]), confirm: Data([4, 5]))), #"{"confirm":"BAU=","id":8,"sealed":"AQID","t":"pair_key"}"#),
        (.pairKeyOK(PairKeyOK(re: 8)), #"{"re":8,"t":"pair_key_ok"}"#),
        // ADR-091: pair keys.
        (
            .hello(Hello(
                id: 1, role: "phone", app: "simple-capture 0.2.0", deviceID: "0123abcd00000000000000000000beef", keyID: "0123456789abcdef",
                keyProof: Data([6, 7]))),
            #"{"app":"simple-capture 0.2.0","device_id":"0123abcd00000000000000000000beef","id":1,"key_id":"0123456789abcdef","key_proof":"Bgc=","proto":[1],"role":"phone","t":"hello"}"#
        ),
        (
            .pair(PairRequest(
                id: 7, macID: "89abcdef", macName: "Ada’s Mac", deviceID: "89abcdef0011223344556677", role: "mac", epk: key,
                features: ["pair_keys"])),
            #"{"device_id":"89abcdef0011223344556677","epk":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=","features":["pair_keys"],"id":7,"mac_id":"89abcdef","mac_name":"Ada’s Mac","role":"mac","t":"pair"}"#
        ),
        (
            .pairOK(PairOK(
                re: 7, deviceID: "0123abcd", deviceName: "Test iPhone", model: "iPhone18,1", key: nil, role: "phone", epk: key,
                confirm: Data([4, 5]), keyID: "0123456789abcdef")),
            #"{"confirm":"BAU=","device_id":"0123abcd","device_name":"Test iPhone","epk":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=","key_id":"0123456789abcdef","model":"iPhone18,1","re":7,"role":"phone","t":"pair_ok"}"#
        ),
        (.pairDone(PairDone(confirm: Data([8, 9]))), #"{"confirm":"CAk=","t":"pair_done"}"#),
        // ADR-085: feature "remote".
        (.remoteState(RemoteStateRequest(id: 20, since: 0, waitMs: 20000)), #"{"id":20,"since":0,"t":"remote_state","wait_ms":20000}"#),
        (
            .remoteStateOK(RemoteStateOK(re: 20, seq: 7, state: RemoteState(
                phase: .recording, elapsedNs: 42_000_000_000, sourceName: "Built-in Display",
                camera: RemoteCamera(present: true, visible: false),
                can: RemoteCan(record: true, pause: true, switch: true, camera: true, mark: true), markers: 2))),
            #"{"re":20,"seq":7,"state":{"camera":{"present":true,"visible":false},"can":{"camera":true,"mark":true,"pause":true,"record":true,"switch":true},"elapsed_ns":42000000000,"markers":2,"phase":"recording","source_name":"Built-in Display"},"t":"remote_state_ok"}"#
        ),
        (
            .remoteStateOK(RemoteStateOK(re: 21, seq: 8, state: RemoteState(phase: .countdown, countdownLeft: 3))),
            #"{"re":21,"seq":8,"state":{"camera":{"present":false,"visible":false},"can":{"camera":false,"mark":false,"pause":false,"record":false,"switch":false},"countdown_left":3,"elapsed_ns":0,"markers":0,"phase":"countdown"},"t":"remote_state_ok"}"#
        ),
        (
            .remoteStateOK(RemoteStateOK(re: 22, seq: 9, state: RemoteState(phase: .failed, error: "No screen recording permission"))),
            #"{"re":22,"seq":9,"state":{"camera":{"present":false,"visible":false},"can":{"camera":false,"mark":false,"pause":false,"record":false,"switch":false},"elapsed_ns":0,"error":"No screen recording permission","markers":0,"phase":"failed"},"t":"remote_state_ok"}"#
        ),
        (.remoteAction(RemoteActionRequest(id: 23, action: .stop)), #"{"action":"stop","id":23,"t":"remote_action"}"#),
        (
            .remoteAction(RemoteActionRequest(id: 24, action: .mark, expect: .recording, label: "Intro done")),
            #"{"action":"mark","expect":"recording","id":24,"label":"Intro done","t":"remote_action"}"#
        ),
        (
            .remoteAction(RemoteActionRequest(id: 25, action: .switch, expect: .paused, source: "69733382")),
            #"{"action":"switch","expect":"paused","id":25,"source":"69733382","t":"remote_action"}"#
        ),
        (
            .remoteActionOK(RemoteActionOK(re: 23, seq: 10, state: RemoteState(phase: .stopping), pending: true)),
            #"{"pending":true,"re":23,"seq":10,"state":{"camera":{"present":false,"visible":false},"can":{"camera":false,"mark":false,"pause":false,"record":false,"switch":false},"elapsed_ns":0,"markers":0,"phase":"stopping"},"t":"remote_action_ok"}"#
        ),
        (.remoteSources(RemoteSourcesRequest(id: 26)), #"{"id":26,"t":"remote_sources"}"#),
        (
            .remoteSourcesOK(RemoteSourcesOK(re: 26, sources: [
                RemoteSource(id: "69733382", name: "Built-in Retina Display", current: true),
                RemoteSource(id: "2", name: "LG UltraFine", current: false),
            ], pickOnMac: true)),
            #"{"pick_on_mac":true,"re":26,"sources":[{"current":true,"id":"69733382","kind":"display","name":"Built-in Retina Display"},{"current":false,"id":"2","kind":"display","name":"LG UltraFine"}],"t":"remote_sources_ok"}"#
        ),
        (
            .error(ErrorMessage(re: 23, code: .forbidden, message: "remote control is off on this Mac")),
            #"{"code":"forbidden","message":"remote control is off on this Mac","re":23,"t":"error"}"#
        ),
        // ADR-086: features "clock" and "capture".
        (.ping(Ping(id: 30, t1: 1_000_000_000_123)), #"{"id":30,"t":"ping","t1":1000000000123}"#),
        (
            .pong(Pong(re: 30, t1: 1_000_000_000_123, t2: 7_000_000_400_000, t3: 7_000_000_450_000)),
            #"{"re":30,"t":"pong","t1":1000000000123,"t2":7000000400000,"t3":7000000450000}"#
        ),
        (.capHello(CapHelloRequest(id: 31)), #"{"id":31,"t":"cap_hello"}"#),
        (
            .capHelloOK(CapHelloOK(re: 31, mic: true, camera: .front, state: .waiting, freeBytes: 64_000_000_000)),
            #"{"camera":"front","free_bytes":64000000000,"mic":true,"re":31,"state":"waiting","t":"cap_hello_ok"}"#
        ),
        (
            .capHelloOK(CapHelloOK(re: 32, mic: true, camera: nil, state: .armed, session: "5f1c2a9e0b7d4c31", freeBytes: 900_000_000)),
            #"{"camera":null,"free_bytes":900000000,"mic":true,"re":32,"session":"5f1c2a9e0b7d4c31","state":"armed","t":"cap_hello_ok"}"#
        ),
        (
            .capArm(CapArmRequest(
                id: 33, session: "5f1c2a9e0b7d4c31", mic: false, camera: .back, title: "Walkthrough", macProjectID: "p-42")),
            #"{"camera":"back","id":33,"mac_project_id":"p-42","mic":false,"session":"5f1c2a9e0b7d4c31","t":"cap_arm","title":"Walkthrough"}"#
        ),
        (
            .capArm(CapArmRequest(id: 34, session: "5f1c2a9e0b7d4c31", mic: true, camera: nil)),
            #"{"camera":null,"id":34,"mic":true,"session":"5f1c2a9e0b7d4c31","t":"cap_arm"}"#
        ),
        (
            .capArmOK(CapArmOK(re: 33, tracks: [
                CaptureTrackInfo(kind: "camera", codec: "hevc", width: 1920, height: 1080, fps: 30),
                CaptureTrackInfo(kind: "mic", codec: "aac", sampleRate: 48000),
            ])),
            #"{"re":33,"t":"cap_arm_ok","tracks":[{"codec":"hevc","fps":30,"height":1080,"kind":"camera","width":1920},{"codec":"aac","kind":"mic","sample_rate":48000}]}"#
        ),
        (
            .capSync(CapSyncRequest(
                id: 35, session: "5f1c2a9e0b7d4c31", anchorMacNs: 1_000_000_000_000, offsetNs: -5_000_123_456, skewPpm: 12.5,
                rttNs: 3_400_000)),
            #"{"anchor_mac_ns":1000000000000,"id":35,"offset_ns":-5000123456,"rtt_ns":3400000,"session":"5f1c2a9e0b7d4c31","skew_ppm":12.5,"t":"cap_sync"}"#
        ),
        (.capOK(CapOK(re: 35, state: .armed)), #"{"re":35,"state":"armed","t":"cap_ok"}"#),
        (
            .capStart(CapStartRequest(id: 36, session: "5f1c2a9e0b7d4c31", startMacNs: 1_000_000_000_000)),
            #"{"id":36,"session":"5f1c2a9e0b7d4c31","start_mac_ns":1000000000000,"t":"cap_start"}"#
        ),
        (
            .capPause(CapPauseRequest(id: 37, session: "5f1c2a9e0b7d4c31", atMacNs: 1_020_000_000_000)),
            #"{"at_mac_ns":1020000000000,"id":37,"session":"5f1c2a9e0b7d4c31","t":"cap_pause"}"#
        ),
        (
            .capResume(CapResumeRequest(id: 38, session: "5f1c2a9e0b7d4c31", atMacNs: 1_025_000_000_000)),
            #"{"at_mac_ns":1025000000000,"id":38,"session":"5f1c2a9e0b7d4c31","t":"cap_resume"}"#
        ),
        (
            .capStop(CapStopRequest(id: 39, session: "5f1c2a9e0b7d4c31", atMacNs: 1_093_500_000_000)),
            #"{"at_mac_ns":1093500000000,"id":39,"session":"5f1c2a9e0b7d4c31","t":"cap_stop"}"#
        ),
        (
            .capStopOK(CapStopOK(re: 39, project: "cap-5f1c2a9e0b7d4c31", totalBytes: 2_700_000_000, ended: "stopped")),
            #"{"ended":"stopped","project":"cap-5f1c2a9e0b7d4c31","re":39,"t":"cap_stop_ok","total_bytes":2700000000}"#
        ),
        (.capCancel(CapCancelRequest(id: 40, session: "5f1c2a9e0b7d4c31")), #"{"id":40,"session":"5f1c2a9e0b7d4c31","t":"cap_cancel"}"#),
        (.capStatus(CapStatusRequest(id: 41)), #"{"id":41,"t":"cap_status"}"#),
        (
            .capStatusOK(CapStatusOK(
                re: 41, state: .recording, session: "5f1c2a9e0b7d4c31", elapsedNs: 42_000_000_000, freeBytes: 30_000_000_000,
                warning: "Storage almost full")),
            #"{"elapsed_ns":42000000000,"free_bytes":30000000000,"re":41,"session":"5f1c2a9e0b7d4c31","state":"recording","t":"cap_status_ok","warning":"Storage almost full"}"#
        ),
        (
            .capStatusOK(CapStatusOK(re: 42, state: .failed, elapsedNs: 0, freeBytes: 1, ended: "interrupted:call")),
            #"{"elapsed_ns":0,"ended":"interrupted:call","free_bytes":1,"re":42,"state":"failed","t":"cap_status_ok"}"#
        ),
        (.capList(CapListRequest(id: 43)), #"{"id":43,"t":"cap_list"}"#),
        (
            .capListOK(CapListOK(re: 43, captures: [
                CaptureSummary(
                    session: "5f1c2a9e0b7d4c31", project: "cap-5f1c2a9e0b7d4c31", macProjectID: "p-42", state: .finished,
                    bytes: 2_700_000_000, merged: false),
                CaptureSummary(session: "0123456789abcdef", project: "cap-0123456789abcdef", state: .finished, bytes: 10, merged: true),
            ])),
            #"{"captures":[{"bytes":2700000000,"mac_project_id":"p-42","merged":false,"project":"cap-5f1c2a9e0b7d4c31","session":"5f1c2a9e0b7d4c31","state":"finished"},{"bytes":10,"merged":true,"project":"cap-0123456789abcdef","session":"0123456789abcdef","state":"finished"}],"re":43,"t":"cap_list_ok"}"#
        ),
        // ADR-088: feature "capture_preview".
        (.capPreview(CapPreviewRequest(id: 44)), #"{"id":44,"t":"cap_preview"}"#),
        (.capPreview(CapPreviewRequest(id: 45, sinceSeq: 17)), #"{"id":45,"since_seq":17,"t":"cap_preview"}"#),
        (
            .capPreviewOK(CapPreviewOK(re: 45, seq: 18, jpeg: Data([0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0xFF, 0xD9]), width: 320, height: 180, mirrored: true)),
            #"{"height":180,"jpeg":"/9j/4AAQ/9k=","mirrored":true,"re":45,"seq":18,"t":"cap_preview_ok","width":320}"#
        ),
        (
            .capPreviewOK(CapPreviewOK(re: 46, seq: 1, jpeg: Data([0xFF, 0xD8]), width: 180, height: 320)),
            #"{"height":320,"jpeg":"/9g=","re":46,"seq":1,"t":"cap_preview_ok","width":180}"#
        ),
    ]

    func testGoldenBytes() throws {
        for (message, json) in Self.golden {
            let bytes = try message.encoded()
            XCTAssertEqual(String(decoding: bytes, as: UTF8.self), json, message.t)
        }
    }

    func testRoundTrip() throws {
        for (message, json) in Self.golden {
            XCTAssertEqual(try Message.decode(Data(json.utf8)), message, message.t)
            XCTAssertEqual(try Message.decode(try message.encoded()), message, message.t)
        }
    }

    func testEveryTypeIsCovered() {
        let covered = Set(Self.golden.map { $0.0.t })
        XCTAssertEqual(covered, Set(Message.allTypes))
        XCTAssertEqual(Message.allTypes.count, 57)
    }

    func testEveryErrorCodeRoundTrips() throws {
        let names = [
            "version_unsupported", "bad_request", "unknown_type", "not_found", "not_ready", "changed", "busy", "io",
            "too_large", "canceled", "internal", "forbidden", "no_space",
        ]
        XCTAssertEqual(LinkErrorCode.all.map(\.rawValue), names)
        for code in LinkErrorCode.all {
            let m = Message.error(ErrorMessage(re: 9, code: code, message: "m"))
            XCTAssertEqual(try Message.decode(try m.encoded()), m)
        }
    }

    func testIdAndRe() {
        let requests = Self.golden.filter { $0.0.id != nil }.map(\.0.t)
        XCTAssertEqual(
            Set(requests),
            ["hello", "list", "manifest", "get", "done", "ping", "pair", "exports", "get_export", "put_begin", "put", "put_end", "put_commit",
             "put_cancel", "pair_key", "remote_state", "remote_action", "remote_sources", "cap_hello", "cap_arm", "cap_sync", "cap_start",
             "cap_pause", "cap_resume", "cap_stop", "cap_cancel", "cap_status", "cap_list", "cap_preview"])
        let replies = Self.golden.filter { $0.0.re != nil }.map(\.0.t)
        XCTAssertEqual(
            Set(replies),
            ["hello_ok", "list_ok", "manifest_ok", "get_ok", "get_end", "done_ok", "pong", "pair_ok", "error", "exports_ok", "put_begin_ok",
             "put_ok", "put_end_ok", "put_commit_ok", "put_cancel_ok", "pair_key_ok", "remote_state_ok", "remote_action_ok",
             "remote_sources_ok", "cap_hello_ok", "cap_arm_ok", "cap_ok", "cap_stop_ok", "cap_status_ok", "cap_list_ok", "cap_preview_ok"])
    }

    func testUnknownKeysAreIgnored() throws {
        let m = try Message.decode(Data(#"{"t":"ping","id":3,"future":{"x":[1,2]}}"#.utf8))
        XCTAssertEqual(m, .ping(Ping(id: 3)))
    }

    func testKeyOrderDoesNotMatter() throws {
        let m = try Message.decode(Data(#"{"offset":0,"t":"get","rev":"r","id":1,"path":"a","project":"p"}"#.utf8))
        XCTAssertEqual(m, .get(GetRequest(id: 1, project: "p", rev: "r", path: "a", offset: 0)))
    }

    func testUnknownTypeKeepsId() throws {
        XCTAssertEqual(try Message.decode(Data(#"{"t":"teleport","id":12}"#.utf8)), .unknown(t: "teleport", id: 12))
        XCTAssertEqual(try Message.decode(Data(#"{"t":"teleport"}"#.utf8)), .unknown(t: "teleport", id: nil))
    }

    func testUnknownRemoteValuesSurviveAndStateKeysAreOptional() throws {
        let m = try Message.decode(Data(
            #"{"t":"remote_state_ok","re":1,"seq":2,"state":{"phase":"rehearsing","elapsed_ns":5,"camera":{"present":false,"visible":false},"can":{"record":false,"pause":false,"switch":false,"camera":false,"mark":false,"zoom":true},"markers":0,"future":1}}"#
                .utf8))
        guard case .remoteStateOK(let ok) = m else { return XCTFail("\(m)") }
        XCTAssertEqual(ok.state.phase.rawValue, "rehearsing")
        XCTAssertNil(ok.state.countdownLeft)
        XCTAssertNil(ok.state.sourceName)
        let a = try Message.decode(Data(#"{"t":"remote_action","id":3,"action":"zoom"}"#.utf8))
        XCTAssertEqual(a, .remoteAction(RemoteActionRequest(id: 3, action: RemoteActionKind(rawValue: "zoom"))))
        let e = try Message.decode(Data(#"{"t":"error","re":3,"code":"no_space","message":"full"}"#.utf8))
        XCTAssertEqual(e, .error(ErrorMessage(re: 3, code: .noSpace, message: "full")))
    }

    func testUnknownCodesAndStatesSurvive() throws {
        let m = try Message.decode(Data(#"{"t":"error","code":"from_the_future","message":""}"#.utf8))
        guard case .error(let e) = m else { return XCTFail("\(m)") }
        XCTAssertEqual(e.code.rawValue, "from_the_future")
        XCTAssertNil(e.re)
    }

    func testMalformedInput() {
        XCTAssertThrowsError(try Message.decode(Data("not json".utf8))) {
            guard case LinkProtocolError.badJSON = $0 else { return XCTFail("\($0)") }
        }
        XCTAssertThrowsError(try Message.decode(Data(#"{"id":1}"#.utf8))) {
            guard case LinkProtocolError.badJSON = $0 else { return XCTFail("\($0)") }
        }
        XCTAssertThrowsError(try Message.decode(Data("[1]".utf8)))
        XCTAssertThrowsError(try Message.decode(Data(#"{"t":"get","id":1,"project":"p"}"#.utf8))) {
            XCTAssertEqual($0 as? LinkProtocolError, .badMessage(t: "get", detail: "missing rev"))
        }
        XCTAssertThrowsError(try Message.decode(Data(#"{"t":"ping","id":"one"}"#.utf8)))
        XCTAssertThrowsError(try Message.decode(Data(#"{"t":"pair_ok","re":1,"device_id":"d","device_name":"n","model":"m","key":"%%"}"#.utf8)))
    }

    func testListNullsAreExplicit() throws {
        let p = ProjectSummary(
            id: "p", name: "n", title: "t", createdAt: "c", durationNs: 1, bytes: 2, rev: nil, state: .busy, poster: nil)
        let text = String(decoding: try Message.listOK(ListOK(re: 1, projects: [p])).encoded(), as: UTF8.self)
        XCTAssertTrue(text.contains(#""rev":null"#))
        XCTAssertTrue(text.contains(#""poster":null"#))
        XCTAssertFalse(text.contains("edited"), "a listing without the time is as it always was")
    }

    func testAListingSaysWhenAProjectWasChanged() throws {
        let p = ProjectSummary(
            id: "p", name: "n", title: "t", createdAt: "c", durationNs: 1, bytes: 2, rev: nil, state: .busy, poster: nil,
            edited: ProjectEdit(at: 1_798_000_000_123, base: 5))
        let data = try Message.listOK(ListOK(re: 1, projects: [p])).encoded()
        XCTAssertTrue(String(decoding: data, as: UTF8.self).contains(#""edited":{"at":1798000000123,"base":5}"#))
        guard case .listOK(let back) = try Message.decode(data) else { return XCTFail("not a listing") }
        XCTAssertEqual(back.projects, [p])
        let old = #"{"t":"list_ok","re":1,"projects":[{"id":"p","name":"n","title":"t","created_at":"c","duration_ns":1,"bytes":2,"rev":null,"state":"ready","poster":null}]}"#
        guard case .listOK(let older) = try Message.decode(Data(old.utf8)) else { return XCTFail("not a listing") }
        XCTAssertNil(older.projects[0].edited)
    }
}

final class PushVocabularyTests: XCTestCase {
    func testExportKindFromExtension() {
        XCTAssertEqual(ExportKind.of(fileName: "a.mp4"), .video)
        XCTAssertEqual(ExportKind.of(fileName: "a.MOV"), .video)
        XCTAssertEqual(ExportKind.of(fileName: "a b.m4v"), .video)
        XCTAssertEqual(ExportKind.of(fileName: "loop.gif"), .gif)
        XCTAssertNil(ExportKind.of(fileName: "notes.txt"))
        XCTAssertNil(ExportKind.of(fileName: "mp4"))
        XCTAssertNil(ExportKind.of(fileName: ".mp4"))
    }

    func testNames() {
        XCTAssertTrue(LinkPath.isValidName("Take 1.sc"))
        XCTAssertTrue(LinkPath.isValidName("Café.mp4"))
        XCTAssertFalse(LinkPath.isValidName("a/b.mp4"))
        XCTAssertFalse(LinkPath.isValidName(".hidden.mp4"))
        XCTAssertFalse(LinkPath.isValidName(".."))
        XCTAssertFalse(LinkPath.isValidName(""))
        XCTAssertFalse(LinkPath.isValidName("Cafe\u{301}.mp4"), "not NFC")
    }

    func testPingTimesAreOptionalAndUnknownCaptureValuesSurvive() throws {
        XCTAssertEqual(try Message.decode(Data(#"{"t":"pong","re":6}"#.utf8)), .pong(Pong(re: 6)))
        XCTAssertEqual(try Message.decode(Data(#"{"t":"ping","id":6}"#.utf8)), .ping(Ping(id: 6)))
        let hello = try Message.decode(Data(#"{"t":"cap_hello_ok","re":1,"mic":false,"state":"rehearsing","free_bytes":5,"future":1}"#.utf8))
        guard case .capHelloOK(let h) = hello else { return XCTFail("\(hello)") }
        XCTAssertNil(h.camera)
        XCTAssertEqual(h.state.rawValue, "rehearsing")
        let arm = try Message.decode(Data(#"{"t":"cap_arm","id":2,"session":"0123456789abcdef","mic":true,"camera":"wide"}"#.utf8))
        guard case .capArm(let a) = arm else { return XCTFail("\(arm)") }
        XCTAssertEqual(a.camera?.rawValue, "wide")
        XCTAssertNil(a.title)
        XCTAssertNil(a.macProjectID)
    }

    func testSyncSampleMatchesTheRustFormulas() {
        // Phone 5 s ahead, 2 ms each way, 100 µs on the phone.
        let s = SyncSample(t1: 1_000_000_000, t2: 6_002_000_000, t3: 6_002_100_000, t4: 1_004_100_000)
        XCTAssertEqual(s.delayNs, 4_000_000)
        XCTAssertEqual(s.offsetNs, 5_000_000_000)
        let json = String(decoding: try! JSONEncoder().encode(s), as: UTF8.self)
        XCTAssertTrue(json.contains(#""t1":1000000000"#), json)
    }

    func testCaptureRolesAndSessionIDs() {
        XCTAssertEqual(CaptureRoles(mic: true, camera: true).txt, "mc")
        XCTAssertEqual(CaptureRoles(mic: true, camera: false).txt, "m")
        XCTAssertEqual(CaptureRoles(mic: false, camera: true).txt, "c")
        XCTAssertNil(CaptureRoles(mic: false, camera: false).txt)
        XCTAssertEqual(CaptureRoles(txt: "cm"), CaptureRoles(mic: true, camera: true))
        XCTAssertEqual(CaptureRoles(txt: "c"), CaptureRoles(mic: false, camera: true))
        XCTAssertNil(CaptureRoles(txt: ""))
        XCTAssertNil(CaptureRoles(txt: "x"))
        XCTAssertNil(CaptureRoles(txt: nil))
        XCTAssertTrue(CaptureSessionID.isValid("5f1c2a9e0b7d4c31"))
        XCTAssertFalse(CaptureSessionID.isValid("5F1C2A9E0B7D4C31"))
        XCTAssertFalse(CaptureSessionID.isValid("../../x"))
        XCTAssertFalse(CaptureSessionID.isValid("abc"))
        XCTAssertEqual(CaptureSessionID.project("5f1c2a9e0b7d4c31"), "cap-5f1c2a9e0b7d4c31")
        XCTAssertEqual(CaptureSessionID.session(ofProject: "cap-5f1c2a9e0b7d4c31"), "5f1c2a9e0b7d4c31")
        XCTAssertNil(CaptureSessionID.session(ofProject: "cap-../x"))
        XCTAssertNil(CaptureSessionID.session(ofProject: "p1"))
    }

    func testUnknownPushKindSurvives() throws {
        let m = try Message.decode(Data(#"{"t":"put_begin","id":1,"kind":"album","name":"x","total_bytes":0,"files":[]}"#.utf8))
        guard case .putBegin(let p) = m else { return XCTFail("\(m)") }
        XCTAssertEqual(p.kind.rawValue, "album")
    }
}
