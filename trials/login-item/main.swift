// SPDX-License-Identifier: AGPL-3.0-only
// 1b trial: registers the bundled hub with macOS as a background item (SMAppService), as the app will when
// "Keep Frazy running" is turned on. Run the program inside the bundle with one of: register, unregister, status.
import Foundation
import ServiceManagement

let service = SMAppService.agent(plistName: "ai.frazy.trial.login-item.hub.plist")

func status() -> String {
    switch service.status {
    case .notRegistered: return "not registered"
    case .enabled: return "enabled"
    case .requiresApproval: return "requires approval in System Settings"
    case .notFound: return "not found"
    @unknown default: return "unknown (\(service.status.rawValue))"
    }
}

do {
    switch CommandLine.arguments.dropFirst().first {
    case "register": try service.register()
    case "unregister": try service.unregister()
    case "status": break
    default:
        print("usage: register | unregister | status")
        exit(2)
    }
    print(status())
} catch {
    let e = error as NSError
    print("failed: \(e.domain) \(e.code): \(e.localizedDescription) (status: \(status()))")
    exit(1)
}
