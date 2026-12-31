import Foundation
@preconcurrency import Shared

struct TunnelError: Error {
    let message: String
}

/// `TunnelFfi.status()` JSON.
struct TunnelStatus: Decodable {
    let connected: Bool
    let path: String?
    let rttMs: Int?
    let error: String?
    /// False once the loopback port is gone (iOS reclaims a suspended app's
    /// listening socket); absent from older cores, so it defaults to true.
    let listening: Bool?
}

/// Runs the iroh bridge's blocking control calls on `queue` (so start/open/stop
/// stay ordered), while `status()`, `networkChanged()`, and `closeRpc()` bypass
/// it so a slow 20 s dial can never block switching, probing, or teardown.
/// Direct RPC stream reads/writes use dedicated queues.
final class TunnelWorker: @unchecked Sendable {
    private let ffi = TunnelFfi()
    private let queue = DispatchQueue(label: "com.crayen.domovoi.tunnel", qos: .userInitiated)
    private let statusQueue = DispatchQueue(label: "com.crayen.domovoi.tunnel.status", qos: .utility)
    private let rpcSendQueue = DispatchQueue(label: "com.crayen.domovoi.tunnel.send", qos: .userInitiated)
    private let rpcRecvQueue = DispatchQueue(label: "com.crayen.domovoi.tunnel.recv", qos: .userInitiated)
    /// Self-hosted relays, comma separated (`DOMOVOI_RELAYS`); empty uses n0's.
    private let relays = ProcessInfo.processInfo.environment["DOMOVOI_RELAYS"] ?? ""

    func start(key: String, ticket: String, done: @escaping @Sendable (Result<UInt16, TunnelError>) -> Void) {
        queue.async { [ffi, relays] in
            do {
                done(.success(try ffi.start(secretKey: key, ticket: ticket, relays: relays)))
            } catch let error as FfiError {
                done(.failure(TunnelError(message: error.message)))
            } catch {
                done(.failure(TunnelError(message: "\(error)")))
            }
        }
    }

    /// Attempts to open a direct iroh QUIC RPC stream (`domovoi/rpc/1`).
    func openRpc(ticket: String, protocol version: UInt32, done: @escaping @Sendable (Result<Void, TunnelError>) -> Void) {
        queue.async { [ffi] in
            do {
                try ffi.rpcOpen(ticket: ticket, protocol: version)
                done(.success(()))
            } catch let error as FfiError {
                done(.failure(TunnelError(message: error.message)))
            } catch {
                done(.failure(TunnelError(message: "\(error)")))
            }
        }
    }

    func sendRpc(_ text: String, onError: @escaping @Sendable (String) -> Void) {
        rpcSendQueue.async { [ffi] in
            do {
                try ffi.rpcSend(text: text)
            } catch let error as FfiError {
                onError(error.message)
            } catch {
                onError("\(error)")
            }
        }
    }

    /// Reads direct RPC frames with backpressure: waits for `ack()` after each
    /// delivered frame before pulling the next one from Rust.
    func readRpcLoop(
        isActive: @escaping @Sendable () -> Bool,
        onFrame: @escaping @Sendable (Data, UInt64, @escaping @Sendable () -> Void) -> Void,
        onClosed: @escaping @Sendable (String) -> Void
    ) {
        rpcRecvQueue.async { [ffi] in
            let gate = DispatchSemaphore(value: 0)
            while isActive() {
                do {
                    let bytes = try ffi.rpcRecv()
                    if bytes.isEmpty {
                        if isActive() { onClosed("The server closed the connection.") }
                        return
                    }
                    let receivedAt = DispatchTime.now().uptimeNanoseconds
                    onFrame(Data(bytes), receivedAt) { gate.signal() }
                    gate.wait()
                } catch let error as FfiError {
                    if isActive() { onClosed(error.message) }
                    return
                } catch {
                    if isActive() { onClosed("\(error)") }
                    return
                }
            }
        }
    }

    /// Cancels any active RPC stream immediately without waiting behind a dial.
    func closeRpc() {
        statusQueue.async { [ffi] in ffi.rpcClose() }
    }

    func status() async -> TunnelStatus? {
        await withCheckedContinuation { continuation in
            statusQueue.async { [ffi] in
                let json = ffi.status()
                continuation.resume(returning: try? JSONDecoder().decode(TunnelStatus.self, from: Data(json.utf8)))
            }
        }
    }

    func networkChanged() {
        statusQueue.async { [ffi] in ffi.networkChange() }
    }

    func stop() {
        // Cancel an in-flight RPC handshake/send immediately before queueing stop.
        statusQueue.async { [ffi] in ffi.rpcClose() }
        queue.async { [ffi] in ffi.stop() }
    }
}
