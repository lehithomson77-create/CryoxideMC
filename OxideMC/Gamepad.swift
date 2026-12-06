import GameController
import QuartzCore
import SwiftUI

/// Game controllers (Xbox, PlayStation, MFi) and hardware keyboards and
/// mice, read every frame while a world is open.
///
/// Controller: left stick moves (click it to sprint), right stick looks,
/// A jumps, B sneaks (toggle), right trigger breaks / attacks, left trigger
/// places / uses, bumpers and d-pad left/right change the hotbar slot,
/// Y opens the inventory, X drops the held item, d-pad up flies, d-pad down
/// opens chat, Menu pauses. In the inventory: the d-pad or left stick moves
/// between slots, A picks up / puts down, X takes half (or puts one), the
/// right bumper moves a whole stack across, the left bumper throws it out,
/// B or Y closes.
///
/// Keyboard: WASD, Space, Shift (sneak), Control (sprint), 1–9, E, Q, T,
/// Escape. Mouse: move to look, left button breaks, right button places.
final class Gamepad: ObservableObject {
    static let shared = Gamepad()

    /// A controller is connected: the on-screen buttons step aside.
    @Published private(set) var connected = false

    private var link: CADisplayLink?
    private var actions: ControlActions?
    private var lastInput: (Float, Float, Bool, Bool, Bool) = (0, 0, false, false, false)
    private var driving = false
    private var sneakOn = false
    private var sprintOn = false
    private var attackHeld = false
    private var useHeld = false
    private var useRepeat: CFTimeInterval = 0
    private var pressed: Set<String> = []
    private var mouseDelta = (x: Float(0), y: Float(0))
    private var padRepeat: CFTimeInterval = 0
    private var padHeld = false

    private init() {
        let center = NotificationCenter.default
        for name in [Notification.Name.GCControllerDidConnect, .GCControllerDidDisconnect] {
            center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in self?.refresh() }
        }
        center.addObserver(forName: .GCMouseDidConnect, object: nil, queue: .main) { [weak self] note in
            (note.object as? GCMouse).map { self?.watch($0) }
        }
        GCMouse.mice().forEach(watch)
        refresh()
    }

    private func refresh() {
        connected = GCController.controllers().contains { $0.extendedGamepad != nil }
    }

    private func watch(_ mouse: GCMouse) {
        mouse.mouseInput?.mouseMovedHandler = { [weak self] _, dx, dy in
            self?.mouseDelta.x += dx
            self?.mouseDelta.y += dy
        }
    }

    /// Starts reading input for a world; `actions` opens chat and pauses.
    func start(actions: ControlActions) {
        self.actions = actions
        guard link == nil else { return }
        let l = CADisplayLink(target: self, selector: #selector(tick(_:)))
        l.add(to: .main, forMode: .common)
        link = l
    }

    func stop() {
        link?.invalidate()
        link = nil
        actions = nil
        if attackHeld { oxide_action(2) }
        attackHeld = false
        if driving { oxide_input(0, 0, 0, 0, 0) }
        driving = false
    }

    /// Fires `then` once when `down` goes from up to pressed.
    private func edge(_ key: String, _ down: Bool, then: () -> Void) {
        if down && !pressed.contains(key) {
            pressed.insert(key)
            then()
        } else if !down {
            pressed.remove(key)
        }
    }

    private func dead(_ v: Float) -> Float {
        abs(v) < 0.15 ? 0 : (v - (v > 0 ? 0.15 : -0.15)) / 0.85
    }

    @objc private func tick(_ l: CADisplayLink) {
        let engine = Engine.shared
        let dt = Float(max(l.targetTimestamp - l.timestamp, 1.0 / 120.0))
        let menuOpen = engine.inventoryOpen || engine.deathMessage != nil || engine.signEdit != nil
        var forward: Float = 0, strafe: Float = 0
        var jump = false
        var lookX: Float = 0, lookY: Float = 0
        var attack = false, use = false
        var active = false
        let speed = Float(UserDefaults.standard.object(forKey: "lookSensitivity") as? Double ?? 1.0)

        let pad = GCController.current?.extendedGamepad ?? GCController.controllers().first?.extendedGamepad
        if engine.inventoryOpen, let pad {
            inventory(pad, now: l.timestamp)
            if attackHeld { oxide_action(2); attackHeld = false }
            return
        }
        if let pad {
            active = true
            forward = dead(pad.leftThumbstick.yAxis.value)
            strafe = dead(pad.leftThumbstick.xAxis.value)
            let rx = dead(pad.rightThumbstick.xAxis.value), ry = dead(pad.rightThumbstick.yAxis.value)
            // A gentle curve: fine aim near the middle, fast turns at the edge.
            lookX += rx * abs(rx) * 200 * speed * dt
            lookY -= ry * abs(ry) * 140 * speed * dt
            jump = pad.buttonA.isPressed
            attack = pad.rightTrigger.value > 0.4
            use = pad.leftTrigger.value > 0.4
            edge("b", pad.buttonB.isPressed) { sneakOn.toggle() }
            edge("ls", pad.leftThumbstickButton?.isPressed ?? false) { sprintOn = true }
            edge("lb", pad.leftShoulder.isPressed || pad.dpad.left.isPressed) { if !menuOpen { step(-1) } }
            edge("rb", pad.rightShoulder.isPressed || pad.dpad.right.isPressed) { if !menuOpen { step(1) } }
            edge("y", pad.buttonY.isPressed) {
                if engine.inventoryOpen { engine.closeWindow() } else if !menuOpen { engine.openInventory() }
            }
            edge("x", pad.buttonX.isPressed) { if !menuOpen { engine.drop(all: false) } }
            edge("up", pad.dpad.up.isPressed) { if !menuOpen { oxide_action(5) } }
            edge("down", pad.dpad.down.isPressed) { if !menuOpen { actions?.openChat() } }
            edge("menu", pad.buttonMenu.isPressed) {
                if engine.inventoryOpen { engine.closeWindow() } else if engine.deathMessage != nil { engine.respawn() } else { actions?.pause() }
            }
        }

        if let keys = GCKeyboard.coalesced?.keyboardInput {
            let down = { (k: GCKeyCode) in keys.button(forKeyCode: k)?.isPressed ?? false }
            let any = [GCKeyCode.keyW, .keyA, .keyS, .keyD, .spacebar, .leftShift, .leftControl].contains { down($0) }
            if any { active = true }
            if down(.keyW) { forward += 1 }
            if down(.keyS) { forward -= 1 }
            if down(.keyD) { strafe += 1 }
            if down(.keyA) { strafe -= 1 }
            if down(.spacebar) { jump = true }
            if down(.leftControl) && forward > 0 { sprintOn = true }
            let shift = down(.leftShift)
            if shift { active = true }
            // Sneak while Shift is held.
            if shift {
                sneakOn = true
                pressed.insert("shiftHeld")
            } else if pressed.remove("shiftHeld") != nil {
                sneakOn = false
            }
            let digits: [GCKeyCode] = [.one, .two, .three, .four, .five, .six, .seven, .eight, .nine]
            for (i, k) in digits.enumerated() {
                edge("d\(i)", down(k)) { if !menuOpen { engine.selectSlot(i) } }
            }
            edge("e", down(.keyE)) { if engine.inventoryOpen { engine.closeWindow() } else if !menuOpen { engine.openInventory() } }
            edge("q", down(.keyQ)) { if !menuOpen { engine.drop(all: down(.leftControl)) } }
            edge("t", down(.keyT)) { if !menuOpen { actions?.openChat() } }
            edge("esc", down(.escape)) { if engine.inventoryOpen { engine.closeWindow() } else { actions?.pause() } }
        }

        if let mouse = GCMouse.current?.mouseInput {
            if mouseDelta.x != 0 || mouseDelta.y != 0 {
                lookX += mouseDelta.x * 0.15 * speed
                lookY -= mouseDelta.y * 0.15 * speed
                mouseDelta = (0, 0)
            }
            if mouse.leftButton.isPressed { attack = true; active = true }
            if mouse.rightButton?.isPressed ?? false { use = true; active = true }
        }

        if menuOpen {
            if attackHeld { oxide_action(2); attackHeld = false }
            return
        }
        if lookX != 0 || lookY != 0 { oxide_look(lookX, lookY) }

        // Breaking: held like a finger on the screen.
        if attack != attackHeld {
            attackHeld = attack
            oxide_action(attack ? 1 : 2)
        }
        // Placing: once, then again every quarter second while held.
        let now = l.timestamp
        if use && (!useHeld || now - useRepeat > 0.25) {
            oxide_action(3)
            useRepeat = now
        }
        useHeld = use

        if forward <= 0 { sprintOn = false }
        forward = max(-1, min(1, forward))
        strafe = max(-1, min(1, strafe))
        let input = (forward, strafe, jump, sneakOn, sprintOn)
        let changed = input != lastInput
        // Only take over movement while something is held (or just let go),
        // so the touch controls still work.
        if changed && (active || driving) {
            oxide_input(forward, strafe, jump ? 1 : 0, sneakOn ? 1 : 0, sprintOn ? 1 : 0)
            lastInput = input
            driving = forward != 0 || strafe != 0 || jump || sneakOn || sprintOn
        }
    }

    /// The controller while the inventory is open.
    private func inventory(_ pad: GCExtendedGamepad, now: CFTimeInterval) {
        let post = { (a: PadAction) in NotificationCenter.default.post(name: .inventoryPad, object: a) }
        let lx = pad.leftThumbstick.xAxis.value, ly = pad.leftThumbstick.yAxis.value
        var dx = 0, dy = 0
        if pad.dpad.left.isPressed || lx < -0.5 { dx = -1 }
        if pad.dpad.right.isPressed || lx > 0.5 { dx = 1 }
        if pad.dpad.up.isPressed || ly > 0.5 { dy = -1 }
        if pad.dpad.down.isPressed || ly < -0.5 { dy = 1 }
        if dx != 0 || dy != 0 {
            // Once, then repeating while held.
            if !padHeld || now - padRepeat > 0.18 {
                post(.move(dx, dy))
                padRepeat = now + (padHeld ? 0 : 0.2)
                padHeld = true
            }
        } else {
            padHeld = false
        }
        edge("ia", pad.buttonA.isPressed) { post(.press(right: false)) }
        edge("ix", pad.buttonX.isPressed) { post(.press(right: true)) }
        edge("irb", pad.rightShoulder.isPressed) { post(.quickMove) }
        edge("ilb", pad.leftShoulder.isPressed) { post(.drop) }
        edge("ib", pad.buttonB.isPressed) { Engine.shared.closeWindow() }
        edge("y", pad.buttonY.isPressed) { Engine.shared.closeWindow() }
        edge("menu", pad.buttonMenu.isPressed) { Engine.shared.closeWindow() }
        // Don't let these count as presses once the inventory closes.
        for key in ["b", "x", "lb", "rb"] where ["b": pad.buttonB, "x": pad.buttonX, "lb": pad.leftShoulder, "rb": pad.rightShoulder][key]?.isPressed == true {
            pressed.insert(key)
        }
    }

    private func step(_ by: Int) {
        let engine = Engine.shared
        engine.selectSlot((engine.heldSlot + by + 9) % 9)
    }
}
