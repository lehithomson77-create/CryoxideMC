import SwiftUI

struct ChatView: View {
    let server: Server
    @ObservedObject private var engine = Engine.shared
    @Environment(\.dismiss) private var dismiss
    @State private var draft = ""
    @FocusState private var typing: Bool

    var body: some View {
        VStack(spacing: 0) {
            if !engine.inGame && engine.connecting {
                HStack(spacing: 8) {
                    ProgressView()
                    Text(engine.status).foregroundStyle(.secondary)
                }
                .padding(.vertical, 8)
            }
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 4) {
                        ForEach(engine.lines) { line in
                            Text(line.text)
                                .font(.system(.callout, design: .monospaced))
                                .foregroundStyle(color(for: line.kind))
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .id(line.id)
                        }
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                }
                .onChange(of: engine.lines.count) { _ in
                    if let last = engine.lines.last {
                        withAnimation(.easeOut(duration: 0.15)) {
                            proxy.scrollTo(last.id, anchor: .bottom)
                        }
                    }
                }
            }
            Divider()
            HStack(spacing: 8) {
                TextField(engine.inGame ? "Chat, or /command" : "Waiting to join…", text: $draft)
                    .textFieldStyle(.roundedBorder)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .focused($typing)
                    .submitLabel(.send)
                    .onSubmit(send)
                    .disabled(!engine.inGame)
                Button(action: send) {
                    Image(systemName: "paperplane.fill")
                }
                .disabled(!engine.inGame || draft.trimmingCharacters(in: .whitespaces).isEmpty)
            }
            .padding(10)
        }
        // The ad sits in its own strip at the top corner, away from the
        // keyboard and the send button.
        .safeAreaInset(edge: .top, spacing: 0) { CornerBanner() }
        .navigationTitle(server.name)
        .navigationBarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden(true)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Leave") {
                    engine.disconnect()
                    dismiss()
                }
            }
        }
        .alert("Disconnected", isPresented: Binding(get: { engine.disconnectReason != nil }, set: { if !$0 { engine.disconnectReason = nil } })) {
            Button("Back to servers") { dismiss() }
            Button("Stay here", role: .cancel) {}
        } message: {
            Text(engine.disconnectReason ?? "")
        }
        .alert("Server rules", isPresented: Binding(get: { engine.codeOfConduct != nil }, set: { _ in })) {
            Button("Accept") { engine.acceptCodeOfConduct() }
            Button("Leave", role: .cancel) {
                engine.codeOfConduct = nil
                engine.disconnect()
                dismiss()
            }
        } message: {
            Text(engine.codeOfConduct ?? "")
        }
    }

    private func send() {
        engine.sendChat(draft)
        draft = ""
        typing = true
    }

    private func color(for kind: String) -> Color {
        switch kind {
        case "info": return .orange
        case "system", "overlay": return .secondary
        default: return .primary
        }
    }
}
