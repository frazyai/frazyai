// SPDX-License-Identifier: AGPL-3.0-only
// F0b, SwiftUI: the trial chat window. The Rust core is called through UniFFI (gen/frazy_swift_core.swift).
import SwiftUI

@main
struct FrazyApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) var delegate

    var body: some Scene {
        WindowGroup("Frazy — SwiftUI") {
            ChatView(model: delegate.model)
        }
        .defaultSize(width: 520, height: 680)
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    let model = ChatModel()

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func applicationWillTerminate(_ notification: Notification) {
        model.engine.stop()
    }
}
