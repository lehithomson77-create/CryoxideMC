import SwiftUI

/// Every control that can sit on the game screen.
enum ControlKind: String, Codable, CaseIterable, Identifiable {
    case dpad, jump, hotbar, chat, pause
    case sneak, sprint, drop, inventory, attack, use, fly

    var id: String { rawValue }

    var title: String {
        switch self {
        case .dpad: return "Movement pad"
        case .jump: return "Jump"
        case .hotbar: return "Hotbar"
        case .chat: return "Chat"
        case .pause: return "Pause"
        case .sneak: return "Sneak"
        case .sprint: return "Sprint"
        case .drop: return "Drop item"
        case .inventory: return "Inventory"
        case .attack: return "Break / attack"
        case .use: return "Place / use"
        case .fly: return "Fly (creative)"
        }
    }

    var symbol: String {
        switch self {
        case .dpad: return "dpad"
        case .jump: return "chevron.up"
        case .hotbar: return "square.grid.3x1.below.line.grid.1x2"
        case .chat: return "text.bubble"
        case .pause: return "pause.fill"
        case .sneak: return "figure.walk"
        case .sprint: return "hare.fill"
        case .drop: return "arrow.down.to.line"
        case .inventory: return "ellipsis"
        case .attack: return "hammer.fill"
        case .use: return "cube.fill"
        case .fly: return "airplane"
        }
    }

    /// Controls you can add more of from the editor.
    static var addable: [ControlKind] { [.sneak, .sprint, .drop, .inventory, .attack, .use, .fly, .chat, .jump] }
}

struct ControlItem: Codable, Identifiable, Equatable {
    var id = UUID()
    var kind: ControlKind
    /// Centre, as a fraction of the screen's width and height.
    var x: CGFloat
    var y: CGFloat
    var scale: CGFloat = 1
    var opacity: Double = 1
}

/// Where the controls are. Saved on the device; the editor changes it.
final class ControlLayout: ObservableObject {
    static let shared = ControlLayout()
    private static let key = "controlLayout.v1"

    @Published var items: [ControlItem] {
        didSet { save() }
    }

    static let standard: [ControlItem] = [
        ControlItem(kind: .chat, x: 0.07, y: 0.09),
        ControlItem(kind: .pause, x: 0.93, y: 0.09),
        ControlItem(kind: .dpad, x: 0.15, y: 0.73),
        ControlItem(kind: .jump, x: 0.89, y: 0.77),
        ControlItem(kind: .hotbar, x: 0.53, y: 0.87),
    ]

    private init() {
        if let data = UserDefaults.standard.data(forKey: Self.key),
           let saved = try? JSONDecoder().decode([ControlItem].self, from: data), !saved.isEmpty {
            items = saved
        } else {
            items = Self.standard
        }
    }

    private func save() {
        if let data = try? JSONEncoder().encode(items) {
            UserDefaults.standard.set(data, forKey: Self.key)
        }
    }

    func reset() { items = Self.standard }

    func add(_ kind: ControlKind) {
        items.append(ControlItem(kind: kind, x: 0.5, y: 0.45))
    }
}

/// A plain round or square button for the extra controls.
struct ActionButton: View {
    let kind: ControlKind
    var active = false

    var body: some View {
        Image(systemName: kind.symbol)
            .font(.system(size: 20, weight: .bold))
            .frame(width: 56, height: 56)
            .foregroundStyle(.white)
            .background(Circle().fill(active ? Color.white.opacity(0.45) : Color.black.opacity(0.35)))
            .overlay(Circle().stroke(Color.white.opacity(0.6), lineWidth: 1.5))
            .contentShape(Circle())
    }
}

/// Things the controls act on, given by the game screen.
struct ControlActions {
    var openChat: () -> Void
    var pause: () -> Void
}

/// One control, working.
struct LiveControl: View {
    let item: ControlItem
    @ObservedObject var controls: TouchControls
    @ObservedObject var engine: Engine
    let actions: ControlActions
    @State private var holding = false

    var body: some View {
        Group {
            switch item.kind {
            case .dpad: DPad(controls: controls)
            case .jump: JumpButton(controls: controls)
            case .hotbar:
                VStack(spacing: 4) {
                    StatusBars(health: engine.health, food: engine.food, armor: engine.armor)
                    Hotbar(engine: engine) { engine.openInventory() }
                }
            case .chat:
                Button(action: actions.openChat) { ActionButton(kind: .chat) }.accessibilityLabel("Chat")
            case .pause:
                Button(action: actions.pause) { ActionButton(kind: .pause) }.accessibilityLabel("Pause")
            case .sneak:
                Button { controls.sneak.toggle(); controls.push() } label: { ActionButton(kind: .sneak, active: controls.sneak) }
                    .accessibilityLabel("Sneak")
            case .sprint:
                Button { controls.sprint.toggle(); controls.push() } label: { ActionButton(kind: .sprint, active: controls.sprint) }
                    .accessibilityLabel("Sprint")
            case .drop:
                ActionButton(kind: .drop)
                    .onTapGesture { engine.drop(all: false) }
                    .onLongPressGesture(minimumDuration: 0.5) { engine.drop(all: true) }
                    .accessibilityLabel("Drop item")
                    .accessibilityHint("Hold to drop the whole stack")
            case .inventory:
                Button { engine.openInventory() } label: { ActionButton(kind: .inventory) }.accessibilityLabel("Inventory")
            case .attack:
                ActionButton(kind: .attack, active: holding)
                    .gesture(DragGesture(minimumDistance: 0)
                        .onChanged { _ in
                            if !holding { holding = true; oxide_action(1) }
                        }
                        .onEnded { _ in holding = false; oxide_action(2) })
                    .accessibilityLabel("Break or attack")
            case .use:
                Button { oxide_action(3) } label: { ActionButton(kind: .use) }.accessibilityLabel("Place or use")
            case .fly:
                Button { oxide_action(5) } label: { ActionButton(kind: .fly, active: engine.flying) }
                    .accessibilityLabel("Fly")
            }
        }
        .scaleEffect(item.scale)
        .opacity(item.opacity)
    }
}

/// The controls laid out on screen.
struct ControlsOverlay: View {
    @ObservedObject var layout = ControlLayout.shared
    @ObservedObject var controls: TouchControls
    @ObservedObject var engine: Engine
    let actions: ControlActions

    var body: some View {
        GeometryReader { geo in
            ZStack {
                ForEach(layout.items) { item in
                    LiveControl(item: item, controls: controls, engine: engine, actions: actions)
                        .position(x: item.x * geo.size.width, y: item.y * geo.size.height)
                }
            }
        }
    }
}

/// Move, resize, fade, add and remove controls.
struct LayoutEditor: View {
    @ObservedObject var layout = ControlLayout.shared
    @Environment(\.dismiss) private var dismiss
    @State private var selected: UUID?
    @State private var dragOrigin: CGPoint?
    @StateObject private var dummyControls = TouchControls()

    var body: some View {
        GeometryReader { geo in
            ZStack {
                LinearGradient(colors: [Color(red: 0.45, green: 0.65, blue: 0.9), Color(red: 0.35, green: 0.55, blue: 0.3)],
                               startPoint: .top, endPoint: .bottom)
                    .ignoresSafeArea()
                    .onTapGesture { selected = nil }

                ForEach($layout.items) { $item in
                    preview(item)
                        .scaleEffect(item.scale)
                        .opacity(max(item.opacity, 0.3))
                        .overlay(
                            RoundedRectangle(cornerRadius: 10)
                                .stroke(selected == item.id ? Color.yellow : Color.white.opacity(0.5),
                                        style: StrokeStyle(lineWidth: selected == item.id ? 3 : 1, dash: [6, 4]))
                                .padding(-6)
                        )
                        .position(x: item.x * geo.size.width, y: item.y * geo.size.height)
                        .gesture(DragGesture()
                            .onChanged { v in
                                selected = item.id
                                if dragOrigin == nil { dragOrigin = CGPoint(x: item.x, y: item.y) }
                                let o = dragOrigin ?? .zero
                                item.x = min(max(o.x + v.translation.width / geo.size.width, 0.02), 0.98)
                                item.y = min(max(o.y + v.translation.height / geo.size.height, 0.04), 0.96)
                            }
                            .onEnded { _ in dragOrigin = nil })
                        .onTapGesture { selected = item.id }
                        .accessibilityLabel(item.kind.title)
                }

                VStack {
                    toolbar
                    Spacer()
                    if let i = layout.items.firstIndex(where: { $0.id == selected }) {
                        inspector(index: i)
                    } else {
                        Text("Drag controls to move them. Tap one to resize or remove it.")
                            .font(.callout)
                            .padding(10)
                            .background(.ultraThinMaterial, in: Capsule())
                    }
                }
                .padding()
            }
        }
        .statusBarHidden()
    }

    /// What a control looks like, without it doing anything.
    @ViewBuilder private func preview(_ item: ControlItem) -> some View {
        Group {
            switch item.kind {
            case .dpad: DPad(controls: dummyControls)
            case .jump: JumpButton(controls: dummyControls)
            case .hotbar:
                HStack(spacing: 0) {
                    ForEach(0..<9, id: \.self) { _ in
                        Rectangle().fill(Color.black.opacity(0.45)).frame(width: 42, height: 42)
                            .overlay(Rectangle().stroke(Color(white: 0.25), lineWidth: 2))
                    }
                    ActionButton(kind: .inventory).scaleEffect(0.75)
                }
            default: ActionButton(kind: item.kind)
            }
        }
        .allowsHitTesting(false)
        .contentShape(Rectangle())
    }

    private var toolbar: some View {
        HStack {
            Menu {
                ForEach(ControlKind.addable) { kind in
                    Button { layout.add(kind); selected = layout.items.last?.id } label: {
                        Label(kind.title, systemImage: kind.symbol)
                    }
                }
            } label: {
                Label("Add button", systemImage: "plus.circle.fill")
            }
            .buttonStyle(.borderedProminent)
            Button("Reset") { layout.reset(); selected = nil }
                .buttonStyle(.bordered)
            Spacer()
            Button("Done") { dismiss() }
                .buttonStyle(.borderedProminent).tint(.green)
        }
    }

    private func inspector(index i: Int) -> some View {
        let kind = layout.items[i].kind
        return VStack(alignment: .leading, spacing: 6) {
            HStack {
                Label(kind.title, systemImage: kind.symbol).font(.headline)
                Spacer()
                if kind != .pause {
                    Button(role: .destructive) {
                        layout.items.remove(at: i)
                        selected = nil
                    } label: { Label("Remove", systemImage: "trash") }
                }
            }
            HStack {
                Text("Size").frame(width: 60, alignment: .leading)
                Slider(value: $layout.items[i].scale, in: 0.6...1.6)
            }
            HStack {
                Text("Opacity").frame(width: 60, alignment: .leading)
                Slider(value: $layout.items[i].opacity, in: 0.2...1)
            }
        }
        .padding(12)
        .frame(maxWidth: 420)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12))
    }
}
