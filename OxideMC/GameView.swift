import MetalKit
import SwiftUI
import UIKit

// MARK: - 3D view

struct MetalView: UIViewRepresentable {
    final class Coordinator {
        var renderer: Renderer?
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> MTKView {
        let view = MTKView(frame: .zero, device: MTLCreateSystemDefaultDevice())
        view.isUserInteractionEnabled = false
        if let r = Renderer(view: view) {
            context.coordinator.renderer = r
            view.delegate = r
        }
        return view
    }

    func updateUIView(_ uiView: MTKView, context: Context) {}
}

// MARK: - Touch controls state

/// What the on-screen controls are pressing, sent to the engine on change.
final class TouchControls: ObservableObject {
    @Published var forward: Float = 0
    @Published var strafe: Float = 0
    @Published var jump = false
    @Published var sneak = false
    @Published var sprint = false
    private var lastForwardPress = Date.distantPast

    func setDirection(row: Int, col: Int) {
        let newForward: Float = row == 0 ? 1 : (row == 2 ? -1 : 0)
        let newStrafe: Float = col == 0 ? -1 : (col == 2 ? 1 : 0)
        if newForward > 0 && forward <= 0 {
            // Double-tap forward to sprint, like Bedrock.
            let now = Date()
            if now.timeIntervalSince(lastForwardPress) < 0.3 { sprint = true }
            lastForwardPress = now
        }
        if newForward <= 0 { sprint = false }
        forward = newForward
        strafe = newStrafe
        push()
    }

    func push() {
        oxide_input(forward, strafe, jump ? 1 : 0, sneak ? 1 : 0, sprint ? 1 : 0)
    }

    func reset() {
        forward = 0
        strafe = 0
        jump = false
        sneak = false
        sprint = false
        push()
    }
}

// MARK: - Buttons

private struct ControlButtonStyle: ViewModifier {
    var active = false
    var round = false
    func body(content: Content) -> some View {
        content
            .foregroundStyle(.white)
            .background(
                RoundedRectangle(cornerRadius: round ? 40 : 8)
                    .fill(active ? Color.white.opacity(0.45) : Color.black.opacity(0.35))
            )
            .overlay(
                RoundedRectangle(cornerRadius: round ? 40 : 8)
                    .stroke(Color.white.opacity(0.6), lineWidth: 1.5)
            )
    }
}

/// Bedrock's classic D-pad: up, left, right, down, with sneak in the
/// middle. Slide between buttons without lifting; corners walk diagonally.
struct DPad: View {
    @ObservedObject var controls: TouchControls
    @State private var touching = false
    @State private var row = 1
    @State private var col = 1
    private let cell: CGFloat = 54
    private let gap: CGFloat = 4

    private func arrow(_ name: String, r: Int, c: Int) -> some View {
        Image(systemName: name)
            .font(.system(size: 20, weight: .bold))
            .frame(width: cell, height: cell)
            .modifier(ControlButtonStyle(active: touching && row == r && col == c))
            .position(x: CGFloat(c) * (cell + gap) + cell / 2, y: CGFloat(r) * (cell + gap) + cell / 2)
    }

    var body: some View {
        let size = cell * 3 + gap * 2
        ZStack {
            arrow("chevron.up", r: 0, c: 1)
            arrow("chevron.left", r: 1, c: 0)
            arrow("chevron.right", r: 1, c: 2)
            arrow("chevron.down", r: 2, c: 1)
            Image(systemName: controls.sneak ? "circle.fill" : "circle")
                .font(.system(size: 18, weight: .bold))
                .frame(width: cell, height: cell)
                .modifier(ControlButtonStyle(active: controls.sneak))
                .position(x: cell + gap + cell / 2, y: cell + gap + cell / 2)
                .accessibilityLabel("Sneak")
        }
        .frame(width: size, height: size)
        .contentShape(Rectangle())
        .gesture(
            DragGesture(minimumDistance: 0, coordinateSpace: .local)
                .onChanged { v in
                    let c = min(2, max(0, Int(v.location.x / (cell + gap))))
                    let r = min(2, max(0, Int(v.location.y / (cell + gap))))
                    if !touching {
                        touching = true
                        if r == 1 && c == 1 {
                            controls.sneak.toggle()
                        }
                    }
                    row = r
                    col = c
                    controls.setDirection(row: r, col: c)
                }
                .onEnded { _ in
                    touching = false
                    row = 1
                    col = 1
                    controls.setDirection(row: 1, col: 1)
                }
        )
        .accessibilityLabel("Movement pad")
    }
}

struct JumpButton: View {
    @ObservedObject var controls: TouchControls
    @State private var lastTap = Date.distantPast
    var body: some View {
        Image(systemName: "chevron.up")
            .font(.system(size: 26, weight: .heavy))
            .frame(width: 76, height: 76)
            .modifier(ControlButtonStyle(active: controls.jump, round: true))
            .contentShape(Circle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { _ in
                        if !controls.jump {
                            controls.jump = true
                            controls.push()
                            // Double-tap jump: start or stop flying (creative).
                            let now = Date()
                            if now.timeIntervalSince(lastTap) < 0.3 { oxide_action(5) }
                            lastTap = now
                        }
                    }
                    .onEnded { _ in
                        controls.jump = false
                        controls.push()
                    }
            )
            .accessibilityLabel("Jump")
    }
}

// MARK: - HUD

struct StatusBars: View {
    let health: Float
    let food: Int
    var armor: Int = 0

    private func icon(_ value: Int, _ i: Int, full: String, half: String, empty: String) -> String {
        if value >= (i + 1) * 2 { return full }
        if value >= i * 2 + 1 { return half }
        return empty
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
        if armor > 0 {
            HStack(spacing: 1) {
                ForEach(0..<10, id: \.self) { i in
                    Image(systemName: icon(armor, i, full: "shield.fill", half: "shield.lefthalf.filled", empty: "shield"))
                        .foregroundStyle(Color(white: 0.85))
                }
            }
        }
        HStack(spacing: 24) {
            HStack(spacing: 1) {
                ForEach(0..<10, id: \.self) { i in
                    Image(systemName: icon(Int(health.rounded(.up)), i, full: "heart.fill", half: "heart.lefthalf.filled", empty: "heart"))
                        .foregroundStyle(.red)
                }
            }
            HStack(spacing: 1) {
                ForEach(0..<10, id: \.self) { i in
                    Image(systemName: icon(food, 9 - i, full: "circle.fill", half: "circle.righthalf.filled", empty: "circle"))
                        .foregroundStyle(Color(red: 0.78, green: 0.53, blue: 0.25))
                }
            }
        }
        }
        .font(.system(size: 11, weight: .bold))
        .shadow(color: .black.opacity(0.8), radius: 1)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Health \(Int(health)), food \(food)" + (armor > 0 ? ", armour \(armor)" : ""))
    }
}

struct Hotbar: View {
    @ObservedObject var engine: Engine
    var openInventory: () -> Void

    var body: some View {
        HStack(spacing: 0) {
            ForEach(0..<9, id: \.self) { i in
                Button {
                    engine.selectSlot(i)
                } label: {
                    Rectangle()
                        .fill(Color.black.opacity(0.45))
                        .frame(width: 42, height: 42)
                        .overlay {
                            if let item = engine.hotbar[i] { ItemView(item: item, size: 30) }
                        }
                        .overlay(Rectangle().stroke(engine.heldSlot == i ? Color.white : Color(white: 0.25), lineWidth: engine.heldSlot == i ? 3 : 2))
                }
                .accessibilityLabel("Hotbar slot \(i + 1)" + (engine.hotbar[i].map { ", \($0.displayName)" } ?? ""))
            }
            // Inventory, right of the hotbar.
            Button(action: openInventory) {
                Image(systemName: "ellipsis")
                    .font(.system(size: 18, weight: .heavy))
                    .foregroundStyle(.white)
                    .frame(width: 42, height: 42)
                    .background(Color.black.opacity(0.45))
                    .overlay(Rectangle().stroke(Color(white: 0.25), lineWidth: 2))
            }
            .padding(.leading, 6)
            .accessibilityLabel("Inventory")
        }
    }
}

/// The crosshair, with a ring that fills while a block is being broken.
struct Crosshair: View {
    var body: some View {
        TimelineView(.animation) { _ in
            let progress = CGFloat(oxide_break_progress())
            ZStack {
                Rectangle().frame(width: 2, height: 20)
                Rectangle().frame(width: 20, height: 2)
                if progress >= 0 {
                    Circle()
                        .stroke(.black.opacity(0.35), lineWidth: 4)
                        .frame(width: 34, height: 34)
                    Circle()
                        .trim(from: 0, to: progress)
                        .stroke(.white, style: StrokeStyle(lineWidth: 4, lineCap: .round))
                        .rotationEffect(.degrees(-90))
                        .frame(width: 34, height: 34)
                }
            }
        }
        .foregroundStyle(.white.opacity(0.9))
        .shadow(color: .black.opacity(0.6), radius: 1)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// Bedrock-style touch on the world: drag to look, tap to place or use,
/// hold still to break (and keep holding to break more while looking).
final class WorldTouch {
    private var start = Date()
    private var moved: CGFloat = 0
    private var last: CGSize = .zero
    private var breaking = false
    private var holdTimer: DispatchWorkItem?
    private var down = false

    static let holdDelay = 0.35
    static let tapTime = 0.3
    static let slop: CGFloat = 12

    func changed(_ translation: CGSize, lookSpeed: Float) {
        if !down {
            down = true
            start = Date()
            moved = 0
            last = .zero
            breaking = false
            let work = DispatchWorkItem { [weak self] in
                guard let self, self.down, self.moved < Self.slop else { return }
                self.breaking = true
                oxide_action(1)
            }
            holdTimer = work
            DispatchQueue.main.asyncAfter(deadline: .now() + Self.holdDelay, execute: work)
        }
        let dx = translation.width - last.width
        let dy = translation.height - last.height
        last = translation
        moved = max(moved, (translation.width * translation.width + translation.height * translation.height).squareRoot())
        oxide_look(Float(dx) * lookSpeed, Float(dy) * lookSpeed)
    }

    func ended() {
        holdTimer?.cancel()
        holdTimer = nil
        if breaking {
            oxide_action(2)
        } else if Date().timeIntervalSince(start) < Self.tapTime && moved < Self.slop {
            oxide_action(3)
        }
        down = false
        breaking = false
    }
}

/// The last few chat lines, fading after ten seconds, like Minecraft.
struct ChatFeed: View {
    let lines: [ChatLine]
    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { context in
            let recent = lines.suffix(6).filter { context.date.timeIntervalSince($0.time) < 10 }
            VStack(alignment: .leading, spacing: 2) {
                ForEach(recent) { line in
                    Text(line.text)
                        .font(.system(size: 13, design: .monospaced))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(Color.black.opacity(0.45))
                }
            }
            .frame(maxWidth: 420, alignment: .leading)
        }
        .allowsHitTesting(false)
    }
}

// MARK: - Game screen

struct GameView: View {
    let server: Server
    @ObservedObject private var engine = Engine.shared
    @ObservedObject private var gamepad = Gamepad.shared
    @StateObject private var controls = TouchControls()
    @Environment(\.dismiss) private var dismiss
    @State private var touch = WorldTouch()
    @State private var editingLayout = false
    @AppStorage("lookSensitivity") private var sensitivity = 1.0
    @State private var chatOpen = false
    @State private var paused = false
    @State private var invitingFriends = false
    @State private var invited: Set<String> = []
    @State private var draft = ""
    @FocusState private var typing: Bool

    private var lookSpeed: Float { Float(0.3 * sensitivity) }

    var body: some View {
        GeometryReader { geo in
            ZStack {
                MetalView().ignoresSafeArea()
                NameTags()

                // Anywhere that isn't a button: drag to look, tap to place,
                // hold to break.
                Color.clear
                    .contentShape(Rectangle())
                    .gesture(
                        DragGesture(minimumDistance: 0)
                            .onChanged { v in touch.changed(v.translation, lookSpeed: lookSpeed) }
                            .onEnded { _ in touch.ended() }
                    )

                Crosshair()

                if engine.worldReady {
                    hud(in: geo)
                }

                if !engine.worldReady {
                    loading
                }

                if engine.inventoryOpen { InventoryScreen(engine: engine) }
                if chatOpen { chatPanel }
                if paused { pauseMenu }
                if invitingFriends { invitePanel }
                if let message = engine.deathMessage { deathScreen(message) }
                if let edit = engine.signEdit { SignEditor(edit: edit) { engine.setSignText($0) } }
            }
        }
        .ignoresSafeArea()
        .statusBarHidden(true)
        .persistentSystemOverlays(.hidden)
        .onAppear {
            setLandscape(true)
            Gamepad.shared.start(actions: ControlActions(openChat: { chatOpen = true }, pause: { paused = true }))
        }
        .onDisappear {
            Gamepad.shared.stop()
            controls.reset()
            setLandscape(false)
        }
        .alert("Disconnected", isPresented: Binding(get: { engine.disconnectReason != nil }, set: { if !$0 { engine.disconnectReason = nil } })) {
            Button("Back to servers") { dismiss() }
        } message: {
            Text(engine.disconnectReason ?? "")
        }
        .fullScreenCover(isPresented: $editingLayout) { LayoutEditor() }
        .alert("Server rules", isPresented: Binding(get: { engine.codeOfConduct != nil }, set: { _ in })) {
            Button("Accept") { engine.acceptCodeOfConduct() }
            Button("Leave", role: .cancel) {
                engine.codeOfConduct = nil
                leave()
            }
        } message: {
            Text(engine.codeOfConduct ?? "")
        }
    }

    private func hud(in geo: GeometryProxy) -> some View {
        let side = max(geo.safeAreaInsets.leading, 20) + 8
        return ZStack {
            ChatFeed(lines: engine.lines)
                .position(x: side + 220, y: geo.size.height - 210)
            if gamepad.connected {
                // A controller is in charge: just the hotbar and bars.
                VStack(spacing: 4) {
                    StatusBars(health: engine.health, food: engine.food, armor: engine.armor)
                    Hotbar(engine: engine) { engine.openInventory() }
                }
                .position(x: geo.size.width / 2, y: geo.size.height - 44)
            } else {
                ControlsOverlay(controls: controls, engine: engine,
                                actions: ControlActions(openChat: { chatOpen = true }, pause: { paused = true }))
            }
        }
    }

    /// "You died!": respawn, or leave.
    private func deathScreen(_ message: String) -> some View {
        ZStack {
            Color(red: 0.55, green: 0, blue: 0).opacity(0.55).ignoresSafeArea()
            VStack(spacing: 16) {
                Text("You Died!")
                    .font(.system(size: 44, weight: .heavy))
                    .foregroundStyle(.white)
                    .shadow(color: .black, radius: 2)
                Text(message)
                    .font(.system(size: 17, weight: .semibold))
                    .foregroundStyle(.white.opacity(0.9))
                    .multilineTextAlignment(.center)
                Button { engine.respawn() } label: {
                    Text("Respawn").font(.headline).frame(width: 240, height: 44)
                }
                .buttonStyle(.borderedProminent).tint(Color(white: 0.35))
                Button { leave() } label: {
                    Text(engine.isSingleplayer ? "Title screen" : "Leave server").font(.headline).frame(width: 240, height: 44)
                }
                .buttonStyle(.borderedProminent).tint(Color(white: 0.25))
            }
            .padding(30)
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("You died. \(message)")
    }

    private var loading: some View {
        ZStack {
            Color(red: 0.08, green: 0.09, blue: 0.1).ignoresSafeArea()
            VStack(spacing: 14) {
                ProgressView().tint(.white).scaleEffect(1.3)
                Text(engine.inGame ? "Loading the world…" : (engine.status.isEmpty ? "Joining server…" : engine.status))
                    .font(.system(size: 17, weight: .semibold))
                    .foregroundStyle(.white)
                Text(server.name)
                    .font(.system(size: 14))
                    .foregroundStyle(.white.opacity(0.7))
                Button("Cancel") { leave() }
                    .buttonStyle(.bordered)
                    .tint(.white)
                    .padding(.top, 8)
            }
        }
    }

    private var chatPanel: some View {
        ZStack {
            Color.black.opacity(0.4).ignoresSafeArea().onTapGesture { chatOpen = false }
            VStack(spacing: 8) {
                ScrollViewReader { proxy in
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 3) {
                            ForEach(engine.lines.suffix(100)) { line in
                                Text(line.text)
                                    .font(.system(size: 14, design: .monospaced))
                                    .foregroundStyle(line.kind == "info" ? Color.orange : .white)
                                    .textSelection(.enabled)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .id(line.id)
                            }
                        }
                        .padding(8)
                    }
                    .onAppear {
                        if let last = engine.lines.last { proxy.scrollTo(last.id, anchor: .bottom) }
                    }
                    .onChange(of: engine.lines.count) { _ in
                        if let last = engine.lines.last { proxy.scrollTo(last.id, anchor: .bottom) }
                    }
                }
                HStack(spacing: 8) {
                    TextField("Chat, or /command", text: $draft)
                        .textFieldStyle(.roundedBorder)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .focused($typing)
                        .submitLabel(.send)
                        .onSubmit(sendChat)
                    Button("Send", action: sendChat).buttonStyle(.borderedProminent).tint(.orange)
                    Button("Close") { chatOpen = false }.buttonStyle(.bordered).tint(.white)
                }
            }
            .padding(12)
            .frame(maxWidth: 640, maxHeight: 320)
            .background(RoundedRectangle(cornerRadius: 14).fill(Color(white: 0.1).opacity(0.92)))
            .onAppear { typing = true }
        }
    }

    /// Friends to invite to this server.
    private var invitePanel: some View {
        ZStack {
            Color.black.opacity(0.6).ignoresSafeArea().onTapGesture { invitingFriends = false }
            VStack(alignment: .leading, spacing: 10) {
                Text("Invite friends").font(.title2.bold()).foregroundStyle(.white)
                ScrollView {
                    VStack(spacing: 6) {
                        ForEach(engine.oxideFriends) { f in
                            HStack {
                                Circle().fill(f.online ? Color.green : Color.gray).frame(width: 9, height: 9)
                                Text(f.name).foregroundStyle(.white)
                                Spacer()
                                Button(invited.contains(f.uuid) ? "Invited" : "Invite") {
                                    engine.invite(f.uuid)
                                    invited.insert(f.uuid)
                                }
                                .buttonStyle(.borderedProminent)
                                .disabled(invited.contains(f.uuid))
                            }
                        }
                    }
                }
                .frame(width: 300)
                .frame(maxHeight: 240)
                menuButton("Done") { invitingFriends = false }
            }
            .padding(20)
            .background(RoundedRectangle(cornerRadius: 10).fill(Color(white: 0.12)))
        }
    }

    private var pauseMenu: some View {
        ZStack {
            Color.black.opacity(0.6).ignoresSafeArea()
            HStack(alignment: .top, spacing: 30) {
                VStack(spacing: 10) {
                    Text("Game paused").font(.system(size: 28, weight: .bold)).foregroundStyle(.white).padding(.bottom, 6)
                    menuButton("Back to game", prominent: true) { paused = false }
                    menuButton("Edit controls") { editingLayout = true }
                    if engine.friendsServiceOn && !activeIsSingleplayer && !engine.oxideFriends.isEmpty {
                        menuButton("Invite friends") { invitingFriends = true }
                    }
                    menuButton(activeIsSingleplayer ? "Save and quit" : "Disconnect") { leave() }
                }
                if !engine.players.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Players (\(engine.players.count))").font(.headline).foregroundStyle(.white)
                        ScrollView {
                            VStack(alignment: .leading, spacing: 4) {
                                ForEach(engine.players) { p in
                                    HStack {
                                        Text(p.name).foregroundStyle(.white)
                                        Spacer()
                                        PingBars(ping: p.ping)
                                    }
                                    .font(.system(size: 14))
                                    .accessibilityElement(children: .combine)
                                    .accessibilityLabel("\(p.name), ping \(p.ping) milliseconds")
                                }
                            }
                        }
                        .frame(width: 220)
                        .frame(maxHeight: 240)
                    }
                    .padding(12)
                    .background(RoundedRectangle(cornerRadius: 10).fill(Color(white: 0.1).opacity(0.85)))
                }
            }
        }
    }

    private var activeIsSingleplayer: Bool { engine.isSingleplayer }

    private func menuButton(_ title: String, prominent: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: 16, weight: .semibold))
                .frame(width: 260, height: 46)
                .foregroundStyle(prominent ? Color.black : .white)
                .background(RoundedRectangle(cornerRadius: 8).fill(prominent ? Color.orange : Color(white: 0.16)))
        }
    }

    private func sendChat() {
        engine.sendChat(draft)
        draft = ""
    }

    private func leave() {
        controls.reset()
        engine.disconnect()
        dismiss()
    }

    private func setLandscape(_ on: Bool) {
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first else { return }
        let mask: UIInterfaceOrientationMask = on ? .landscape : .allButUpsideDown
        scene.requestGeometryUpdate(.iOS(interfaceOrientations: mask)) { _ in }
    }
}


/// Signal bars for a player's ping, like the game's player list.
struct PingBars: View {
    let ping: Int
    var body: some View {
        let bars = ping < 0 ? 0 : ping < 150 ? 5 : ping < 300 ? 4 : ping < 600 ? 3 : ping < 1000 ? 2 : 1
        HStack(alignment: .bottom, spacing: 1.5) {
            ForEach(0..<5, id: \.self) { i in
                Rectangle()
                    .fill(i < bars ? Color.green : Color.gray.opacity(0.5))
                    .frame(width: 3, height: CGFloat(4 + i * 2))
            }
        }
    }
}

/// Names floating over other players' heads.
struct NameTags: View {
    private struct Tag: Identifiable {
        let id: Int
        let x: Double
        let y: Double
        let name: String
    }

    var body: some View {
        GeometryReader { geo in
            TimelineView(.periodic(from: .now, by: 1.0 / 20.0)) { _ in
                let tags = read(aspect: Float(geo.size.width / max(geo.size.height, 1)))
                ZStack {
                    ForEach(tags) { t in
                        Text(t.name)
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(.white)
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(Color.black.opacity(0.35))
                            .position(x: t.x * geo.size.width, y: t.y * geo.size.height)
                    }
                }
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private func read(aspect: Float) -> [Tag] {
        guard let raw = oxide_name_tags(aspect) else { return [] }
        defer { oxide_free(raw) }
        guard let data = String(cString: raw).data(using: .utf8),
              let list = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]] else { return [] }
        return list.enumerated().compactMap { i, d in
            guard let x = (d["x"] as? NSNumber)?.doubleValue, let y = (d["y"] as? NSNumber)?.doubleValue,
                  let name = d["name"] as? String else { return nil }
            return Tag(id: i, x: x, y: y, name: name)
        }
    }
}


/// Writing on a sign: four short lines.
struct SignEditor: View {
    @State var edit: SignEdit
    let done: (SignEdit) -> Void
    @FocusState private var line: Int?

    var body: some View {
        ZStack {
            Color.black.opacity(0.5).ignoresSafeArea()
            VStack(spacing: 14) {
                Text("Edit sign").font(.headline).foregroundStyle(.white)
                VStack(spacing: 6) {
                    ForEach(0..<4, id: \.self) { i in
                        TextField("", text: Binding(get: { edit.lines[i] }, set: { edit.lines[i] = String($0.prefix(24)) }))
                            .multilineTextAlignment(.center)
                            .font(.system(size: 18, weight: .medium, design: .monospaced))
                            .foregroundStyle(.black)
                            .focused($line, equals: i)
                            .submitLabel(i < 3 ? .next : .done)
                            .onSubmit { if i < 3 { line = i + 1 } else { done(edit) } }
                            .accessibilityLabel("Line \(i + 1)")
                    }
                }
                .padding(.vertical, 14)
                .padding(.horizontal, 20)
                .frame(width: 320)
                .background(RoundedRectangle(cornerRadius: 4).fill(Color(red: 0.72, green: 0.56, blue: 0.35)))
                Button { done(edit) } label: { Text("Done").font(.headline).frame(width: 200, height: 40) }
                    .buttonStyle(.borderedProminent).tint(Color(white: 0.35))
            }
        }
        .onAppear { line = 0 }
    }
}
