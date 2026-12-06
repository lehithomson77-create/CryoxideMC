import SwiftUI

enum MenuPage: String, Identifiable, CaseIterable {
    case settings, controls, mods, about
    var id: String { rawValue }

    var title: String {
        switch self {
        case .settings: return "Settings"
        case .controls: return "Controls"
        case .mods: return "Mods"
        case .about: return "About"
        }
    }

    var symbol: String {
        switch self {
        case .settings: return "gearshape.fill"
        case .controls: return "gamecontroller.fill"
        case .mods: return "puzzlepiece.extension.fill"
        case .about: return "info.circle.fill"
        }
    }
}

/// The launcher's side menu (☰, top left).
struct SideMenu: View {
    @Binding var open: Bool
    var choose: (MenuPage) -> Void

    var body: some View {
        ZStack(alignment: .leading) {
            if open {
                Color.black.opacity(0.35)
                    .ignoresSafeArea()
                    .onTapGesture { withAnimation(.easeOut(duration: 0.2)) { open = false } }
                    .transition(.opacity)
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 10) {
                        Image("Gear")
                            .resizable()
                            .interpolation(.none)
                            .frame(width: 36, height: 36)
                        Text("OxideMC").font(.title2.bold())
                    }
                    .padding(.bottom, 16)
                    ForEach(MenuPage.allCases) { page in
                        Button {
                            withAnimation(.easeOut(duration: 0.2)) { open = false }
                            choose(page)
                        } label: {
                            HStack {
                                Label(page.title, systemImage: page.symbol)
                                if page == .mods {
                                    Text("Experimental")
                                        .font(.caption2.bold())
                                        .padding(.horizontal, 6)
                                        .padding(.vertical, 2)
                                        .background(Capsule().fill(Color.orange.opacity(0.25)))
                                        .foregroundStyle(.orange)
                                }
                                Spacer()
                            }
                            .font(.body.weight(.medium))
                            .padding(.vertical, 10)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                    Spacer()
                    Text("Frost Studios").font(.footnote).foregroundStyle(.secondary)
                }
                .padding(24)
                .frame(width: 280)
                .frame(maxHeight: .infinity)
                .background(.regularMaterial)
                .transition(.move(edge: .leading))
            }
        }
    }
}

struct SettingsPage: View {
    @AppStorage("lookSensitivity") private var sensitivity = 1.0
    @AppStorage("fov") private var fov = 70.0
    @AppStorage("renderDistance") private var renderDistance = 8
    @AppStorage("virtualCursor") private var virtualCursor = false
    @AppStorage("haptics") private var haptics = true
    @AppStorage("soundVolume") private var soundVolume = 1.0

    var body: some View {
        Form {
            Section("Video") {
                VStack(alignment: .leading) {
                    Text("Field of view: \(Int(fov))°")
                    Slider(value: $fov, in: 30...110, step: 1)
                }
                Stepper("Render distance: \(renderDistance) chunks", value: $renderDistance, in: 2...16)
                Text("Lower render distance runs cooler and saves battery. Takes effect when you next join a server.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Section("Sound") {
                VStack(alignment: .leading) {
                    Text("Volume: \(Int(soundVolume * 100))%")
                    Slider(value: $soundVolume, in: 0...1, step: 0.05)
                }
                Text("Sounds come from Mojang the first time they play, after you've signed in once.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Section("Touch") {
                VStack(alignment: .leading) {
                    Text("Look sensitivity: \(sensitivity, specifier: "%.1f")×")
                    Slider(value: $sensitivity, in: 0.3...3, step: 0.1)
                }
                Toggle("Virtual cursor in inventories", isOn: $virtualCursor)
                Toggle("Vibration", isOn: $haptics)
            }
        }
        .onChange(of: fov) { _ in Engine.shared.pushSettings() }
        .onChange(of: renderDistance) { _ in Engine.shared.pushSettings() }
        .navigationTitle("Settings")
    }
}

struct ControlsPage: View {
    @State private var editing = false
    @ObservedObject private var layout = ControlLayout.shared

    var body: some View {
        Form {
            Section {
                Button { editing = true } label: { Label("Edit button layout", systemImage: "rectangle.and.hand.point.up.left.fill") }
                Button("Reset to Bedrock layout", role: .destructive) { layout.reset() }
            } footer: {
                Text("Move, resize and fade any button, or add extra ones: sneak, sprint, drop, break, place, inventory and fly.")
            }
            Section("On screen now") {
                ForEach(layout.items) { item in
                    Label(item.kind.title, systemImage: item.kind.symbol)
                }
            }
        }
        .navigationTitle("Controls")
        .fullScreenCover(isPresented: $editing) { LayoutEditor() }
    }
}

struct ModsPage: View {
    var body: some View {
        List {
            Section {
                VStack(alignment: .leading, spacing: 10) {
                    Label("Experimental", systemImage: "flask.fill")
                        .font(.headline)
                        .foregroundStyle(.orange)
                    Text("Mods written in Rust are on the way: a place to find and install them, and ports of popular Java mods.")
                    Text("Nothing to install yet.")
                        .foregroundStyle(.secondary)
                }
                .padding(.vertical, 6)
            }
        }
        .navigationTitle("Mods")
    }
}

struct AboutPage: View {
    @ObservedObject private var engine = Engine.shared

    var body: some View {
        List {
            Section {
                HStack(spacing: 14) {
                    Image("Gear").resizable().interpolation(.none).frame(width: 64, height: 64)
                    VStack(alignment: .leading) {
                        Text("OxideMC").font(.title2.bold())
                        Text("Minecraft: Java Edition \(engine.gameVersion)").foregroundStyle(.secondary)
                        Text("by Frost Studios").foregroundStyle(.secondary)
                    }
                }
            }
            Section {
                Text("OxideMC is a Minecraft: Java Edition client written from scratch in Rust. It needs no JIT and no Java. Textures and models are downloaded from Mojang after you sign in with the Microsoft account that owns the game.")
                Text("Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
        }
        .navigationTitle("About")
    }
}

/// A side-menu page in its own sheet.
struct MenuPageSheet: View {
    let page: MenuPage
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Group {
                switch page {
                case .settings: SettingsPage()
                case .controls: ControlsPage()
                case .mods: ModsPage()
                case .about: AboutPage()
                }
            }
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
        }
    }
}
