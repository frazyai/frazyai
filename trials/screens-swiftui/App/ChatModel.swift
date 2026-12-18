// SPDX-License-Identifier: AGPL-3.0-only
import Foundation

struct Message: Identifiable {
    let id = UUID()
    let role: String
    var text: String
}

@MainActor
final class ChatModel: ObservableObject {
    @Published var messages: [Message] = []
    @Published var status = "Starting the engine…"
    @Published var ready = false
    @Published var streaming = false
    nonisolated let engine = ChatEngine()

    init() {
        engine.mark(name: "main")
        let dir = Bundle.main.resourceURL!.appendingPathComponent("engine").path
        let engine = self.engine
        Task.detached {
            do {
                let s = try engine.start(engineDir: dir)
                await MainActor.run {
                    self.status = String(format: "Engine ready in %.2f s", s)
                    self.ready = true
                    // For the measuring script: send a prompt as soon as the engine is ready.
                    if let p = ProcessInfo.processInfo.environment["FRAZY_AUTOPROMPT"] { self.send(p) }
                }
            } catch {
                await MainActor.run { self.status = "Engine failed: \(error)" }
            }
        }
    }

    func send(_ text: String) {
        messages.append(Message(role: "user", text: text))
        let history = messages.map { ChatMessage(role: $0.role, content: $0.text) }
        messages.append(Message(role: "assistant", text: ""))
        streaming = true
        engine.send(messages: history, listener: Listener(model: self))
    }

    func cancel() { engine.cancel() }

    fileprivate func append(_ t: String) {
        guard let i = messages.indices.last else { return }
        messages[i].text += t
    }

    fileprivate func finish(_ status: String) {
        self.status = status
        streaming = false
        if messages.last?.text.isEmpty == true { messages.removeLast() }
    }
}

/// Receives the stream on a Rust thread and hops to the main actor. Tokens are grouped into one UI
/// update every ~30 ms: re-laying out a long SwiftUI Text on every token costs ~3x the CPU.
private final class Listener: ChatListener, @unchecked Sendable {
    weak var model: ChatModel?
    private let lock = NSLock()
    private var pending = ""
    private var scheduled = false
    init(model: ChatModel) { self.model = model }

    func onDelta(text: String) {
        lock.lock()
        pending += text
        let schedule = !scheduled
        scheduled = true
        lock.unlock()
        if schedule {
            // Strong captures: Rust drops the listener as soon as the reply ends, and the last update must still land.
            DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(30)) { self.flush() }
        }
    }

    private func take() -> String {
        lock.lock()
        defer { lock.unlock() }
        let t = pending
        pending = ""
        scheduled = false
        return t
    }

    @MainActor private func flush() {
        let t = take()
        if !t.isEmpty { model?.append(t) }
    }

    func onDone(tokensPerSecond: Double, cancelled: Bool) {
        DispatchQueue.main.async {
            self.flush()
            self.model?.finish(cancelled ? "Stopped" : String(format: "%.0f tokens/s", tokensPerSecond))
        }
    }
    func onError(message: String) {
        DispatchQueue.main.async {
            self.flush()
            self.model?.append("\n[error: \(message)]")
            self.model?.finish("Error")
        }
    }
}
