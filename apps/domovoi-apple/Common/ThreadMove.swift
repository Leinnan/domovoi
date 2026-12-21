import App
import SwiftUI

/// The sheet that moves a thread to another project or folder of its machine.
struct ThreadMoveSheet: ViewModifier {
    let move: ThreadMoveView?
    let send: (Event) -> Void

    private func act(_ action: String, _ value: String = "") {
        send(.threadMove(action: action, value: value))
    }

    func body(content: Content) -> some View {
        content.sheet(isPresented: Binding(get: { move?.picker == true }, set: { if !$0 { act("close") } })) {
            if let move {
                NavigationStack {
                    Form {
                        Section {
                            Picker("Project", selection: Binding(get: { move.project }, set: { act("project", $0) })) {
                                Text("Choose a project").tag("")
                                ForEach(move.projects, id: \.value) { Text($0.label).tag($0.value) }
                            }
                            TextField("Or a folder", text: Binding(get: { move.path }, set: { act("path", $0) }), prompt: Text(verbatim: "/path/on/the/machine"))
                                .autocorrectionDisabled()
                        } footer: {
                            VStack(alignment: .leading, spacing: Space.xs) {
                                Text("The next turn works there. Files and branches of the old folder stay where they are.")
                                if let error = move.error {
                                    Text(error).foregroundStyle(.red)
                                }
                            }
                        }
                        .disabled(move.moving)
                    }
                    .formStyle(.grouped)
                    .navigationTitle("Move to Project")
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) { Button("Cancel") { act("close") } }
                        ToolbarItem(placement: .confirmationAction) {
                            Button("Move") { act("confirm") }.disabled(!move.canConfirm)
                        }
                    }
                }
                .frame(idealWidth: 440, idealHeight: 260)
                .presentationDetents([.medium, .large])
            }
        }
    }
}
