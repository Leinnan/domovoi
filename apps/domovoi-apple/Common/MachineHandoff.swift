import App
import SwiftUI

struct MachineHandoffCard: View {
    let move: MachineHandoffView
    let send: (Event) -> Void

    private func act(_ action: String, _ value: String = "") {
        send(.threadHandoff(action: action, value: value))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if !move.status.isEmpty {
                Text(move.status).font(.callout)
            }
            if !move.picker, let error = move.error {
                Text(error).font(.caption).foregroundStyle(.secondary)
            }
            if move.canDecline {
                HStack {
                    if move.canOpen { Button("Review move") { act("open") } }
                    Button("Cancel move") { act("cancel") }
                }
            }
            if move.locked && move.canOpen { Button("Repair destination link") { act("open") } }
            if move.departed {
                if !move.destinationConnected {
                    SecureField("Destination pairing link", text: Binding(get: { move.pairing }, set: { act("pairing", $0) }))
                }
                Button("Open destination thread") {
                    act("openDestination")
                }
                .disabled(!move.destinationConnected && move.pairing.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .sheet(isPresented: Binding(get: { move.picker }, set: { if !$0 { act("close") } })) {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Continue on another machine").font(.headline)
                    if let error = move.error { Text(error).foregroundStyle(.red) }
                    if !move.linkedEnabled {
                        Button("Enable Linked Environments") { act("enable") }
                    } else {
                        if !move.repository.isEmpty { Text(move.repository).foregroundStyle(.secondary) }
                        choices("Machine", move.peers, move.environment, "environment")
                        SecureField("Destination pairing link", text: Binding(get: { move.pairing }, set: { act("pairing", $0) }))
                        Button("Link machine with full access") {
                            act("link")
                        }
                        .disabled(move.loading || move.pairing.trimmingCharacters(in: .whitespaces).isEmpty)
                        choices("Project", move.projects, move.project, "project")
                        if move.canClone {
                            Text(move.cloneUrl).font(.caption).foregroundStyle(.secondary)
                            Button("Clone project on destination") { act("clone") }.disabled(move.loading)
                        }
                        choices("Model", move.models, move.model, "model")
                        if !move.permissions.isEmpty { Text("Permissions: \(move.permissions)").foregroundStyle(.secondary) }
                        TextField("Continuation instructions (optional)", text: Binding(get: { move.prompt }, set: { act("prompt", $0) }), axis: .vertical)
                        if move.loading { ProgressView() }
                        Button("Move Thread") { act("confirm") }
                            .buttonStyle(.borderedProminent)
                            .disabled(!move.canConfirm)
                    }
                    Button("Close") { act("close") }
                }
                .padding()
            }
            .frame(idealWidth: 450, maxHeight: 640)
        }
    }

    @ViewBuilder
    private func choices(_ title: String, _ rows: [ChoiceView], _ selected: String, _ action: String) -> some View {
        if !rows.isEmpty {
            Picker(title, selection: Binding(get: { selected }, set: { act(action, $0) })) {
                Text("Choose \(title.lowercased())").tag("")
                ForEach(rows, id: \.value) { row in Text(row.label).tag(row.value) }
            }
            .disabled(move.loading)
        }
    }
}
