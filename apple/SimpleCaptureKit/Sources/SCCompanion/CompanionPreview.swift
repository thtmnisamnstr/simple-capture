import Foundation
import SCLink
import SCLinkProtocol

/// The Mac's preview of a phone's camera (ADR-088), `cap_preview{device, on: true}` to
/// `cap_preview{device, on: false}` (or `cap_close`): a connection of its own, apart from the
/// capture link, so a picture never holds up an arm, start or stop. It asks `cap_preview` every
/// `timing.previewEvery` and reports each new picture; it never asks a phone that does not list
/// `capture_preview`, and keeps nothing.
///
/// Events: `cap_preview{device, seq, jpeg (base64), width, height, mirrored}` for each new
/// picture, and `cap_preview_none{device, reason}` when there is none to show, with `reason`
/// `not_ready` (no picture yet), `unsupported` (an older phone) or `offline` (the link is lost);
/// it is said once per change.
actor CapturePreview {
    let device: String
    private let connect: @Sendable () async throws -> any LinkConnection
    private let emit: LinkCompanion.Emit
    private let timing: CaptureTiming
    private let log: @Sendable (String) -> Void

    private var connection: (any LinkConnection)?
    private var running = true
    private var loop: Task<Void, Never>?
    private var lastSeq: Int64?
    private var lastNone: String?

    init(
        device: String, connect: @escaping @Sendable () async throws -> any LinkConnection, emit: @escaping LinkCompanion.Emit,
        timing: CaptureTiming, log: @escaping @Sendable (String) -> Void
    ) {
        self.device = device
        self.connect = connect
        self.emit = emit
        self.timing = timing
        self.log = log
    }

    func start() {
        guard loop == nil else { return }
        loop = Task { await self.run() }
    }

    /// Stops asking and closes the connection.
    func stop() async {
        running = false
        loop?.cancel()
        loop = nil
        if let c = connection {
            connection = nil
            await c.close(reason: .done)
        }
    }

    private func run() async {
        while running, !Task.isCancelled {
            let pause = await step()
            guard running else { break }
            try? await Task.sleep(for: pause)
        }
    }

    /// One request; returns how long to wait before the next.
    private func step() async -> Duration {
        if connection == nil {
            do {
                connection = try await connect()
            } catch {
                none("offline")
                return timing.reconnect
            }
        }
        guard let c = connection, running else { return timing.previewEvery }
        let began = ContinuousClock.now
        do {
            let f = try await c.capPreview(sinceSeq: lastSeq)
            guard running else { return timing.previewEvery }
            if f.seq != lastSeq {
                lastSeq = f.seq
                lastNone = nil
                emit([
                    "ev": "cap_preview", "device": .string(device), "seq": .int(f.seq), "jpeg": .string(f.jpeg.base64EncodedString()),
                    "width": .int(Int64(f.width)), "height": .int(Int64(f.height)), "mirrored": .bool(f.mirrored ?? false),
                ])
            }
            return max(.zero, timing.previewEvery - (ContinuousClock.now - began))
        } catch LinkClientError.remote(let code, _) where code == .notReady {
            none("not_ready")
            return timing.previewNotReady
        } catch LinkClientError.remote(let code, _) where code == .unknownType {
            none("unsupported")
            await drop()
            return timing.previewUnsupported
        } catch {
            log("camera preview: \(LinkCompanion.failure(error).code)")
            none("offline")
            await drop()
            return timing.reconnect
        }
    }

    private func drop() async {
        if let c = connection {
            connection = nil
            await c.close(reason: nil)
        }
    }

    private func none(_ reason: String) {
        guard running, lastNone != reason else { return }
        lastNone = reason
        lastSeq = nil
        emit(["ev": "cap_preview_none", "device": .string(device), "reason": .string(reason)])
    }
}
