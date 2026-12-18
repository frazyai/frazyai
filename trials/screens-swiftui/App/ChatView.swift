// SPDX-License-Identifier: AGPL-3.0-only
import SwiftUI

struct ChatView: View {
    @ObservedObject var model: ChatModel
    @State private var input = ""
    @FocusState private var focused: Bool

    var body: some View {
        VStack(spacing: 0) {
            Text(model.status)
                .font(.caption).foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 14).padding(.vertical, 8)
            Divider()
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(spacing: 10) {
                        ForEach(model.messages) { m in
                            Bubble(message: m).id(m.id)
                        }
                    }
                    .padding(14)
                }
                .onChange(of: model.messages.last?.text) {
                    if let id = model.messages.last?.id { proxy.scrollTo(id, anchor: .bottom) }
                }
            }
            Divider()
            HStack(spacing: 8) {
                TextField("Message", text: $input, axis: .vertical)
                    .lineLimit(1...4)
                    .textFieldStyle(.roundedBorder)
                    .focused($focused)
                    .disabled(!model.ready)
                    .onSubmit(submit)
                Button(model.streaming ? "Stop" : "Send", action: submit)
                    .keyboardShortcut(.defaultAction)
                    .tint(model.streaming ? .red : .accentColor)
                    .buttonStyle(.borderedProminent)
                    .disabled(!model.ready)
            }
            .padding(12)
        }
        .onAppear { model.engine.mark(name: "window") }
        .onChange(of: model.ready) { if model.ready { focused = true } }
    }

    private func submit() {
        if model.streaming { model.cancel(); return }
        let t = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty else { return }
        input = ""
        model.send(t)
    }
}

private struct Bubble: View {
    let message: Message
    var body: some View {
        let user = message.role == "user"
        HStack {
            if user { Spacer(minLength: 60) }
            Text(message.text.isEmpty ? " " : message.text)
                .textSelection(.enabled)
                .padding(.horizontal, 11).padding(.vertical, 8)
                .background(user ? Color.accentColor : Color.secondary.opacity(0.15), in: RoundedRectangle(cornerRadius: 12))
                .foregroundStyle(user ? .white : .primary)
            if !user { Spacer(minLength: 60) }
        }
    }
}
