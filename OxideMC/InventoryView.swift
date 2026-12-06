import SwiftUI
import UIKit

/// One slot's contents, as the engine reports it.
struct SlotItem: Equatable {
    let id: Int
    let item: String
    let count: Int
    let durability: Double
    let name: String?
    let glint: Bool

    init?(_ any: Any?) {
        guard let d = any as? [String: Any], let id = (d["id"] as? NSNumber)?.intValue else { return nil }
        self.id = id
        item = d["item"] as? String ?? ""
        count = (d["count"] as? NSNumber)?.intValue ?? 1
        durability = (d["durability"] as? NSNumber)?.doubleValue ?? -1
        name = d["name"] as? String
        glint = d["glint"] as? Bool ?? false
    }

    /// "diamond_pickaxe" → "Diamond Pickaxe" (or the custom name).
    var displayName: String {
        if let name, !name.isEmpty { return name }
        return item.split(separator: "_").map { $0.prefix(1).uppercased() + $0.dropFirst() }.joined(separator: " ")
    }
}

struct InventoryState: Equatable {
    var window = 0
    var menu = "player"
    var title = "Inventory"
    var slots: [SlotItem?] = Array(repeating: nil, count: 46)
    var carried: SlotItem?
    /// Furnaces: cooking progress and fuel left (0...1), -1 elsewhere.
    var progress: Double = -1
    var fuel: Double = -1
    /// Looms: patterns on offer (id, name) and the one picked.
    var loomOptions: [LoomOption] = []
    var loomChosen: String?
}

/// Item icons, cut from the engine's icon atlas once the game's files are
/// loaded. Until then items show as their name's first letters.
final class ItemIcons {
    static let shared = ItemIcons()
    private var atlas: CGImage?
    private var columns = 64
    private var cache: [Int: UIImage] = [:]
    private(set) var version: UInt64 = 0

    /// Picks up a new atlas. Returns true when it changed.
    func refresh() -> Bool {
        var w: UInt32 = 0, h: UInt32 = 0
        var px: UnsafePointer<UInt8>? = nil
        let v = oxide_atlas(0, &w, &h, &px)
        guard v != 0, v != version else { return false }
        var cols: UInt32 = 0
        guard let ptr = oxide_item_atlas(&w, &h, &cols), w > 0, h > 0 else { return false }
        let data = Data(bytes: ptr, count: Int(w) * Int(h) * 4)
        guard let provider = CGDataProvider(data: data as CFData),
              let image = CGImage(width: Int(w), height: Int(h), bitsPerComponent: 8, bitsPerPixel: 32,
                                  bytesPerRow: Int(w) * 4, space: CGColorSpaceCreateDeviceRGB(),
                                  bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                                  provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent) else { return false }
        atlas = image
        columns = Int(cols)
        cache = [:]
        version = v
        return true
    }

    func image(_ id: Int) -> UIImage? {
        if let hit = cache[id] { return hit }
        guard let atlas, id > 0 else { return nil }
        let rect = CGRect(x: (id % columns) * 32, y: (id / columns) * 32, width: 32, height: 32)
        guard let cut = atlas.cropping(to: rect) else { return nil }
        let img = UIImage(cgImage: cut)
        cache[id] = img
        return img
    }
}

/// An item: its icon, stack count and durability bar.
struct ItemView: View {
    let item: SlotItem
    var size: CGFloat = 32

    var body: some View {
        ZStack(alignment: .bottomTrailing) {
            if let img = ItemIcons.shared.image(item.id) {
                Image(uiImage: img)
                    .interpolation(.none)
                    .resizable()
                    .frame(width: size, height: size)
                    .overlay(item.glint ? LinearGradient(colors: [.purple.opacity(0.35), .clear, .purple.opacity(0.3)],
                                                         startPoint: .topLeading, endPoint: .bottomTrailing)
                        .mask(Image(uiImage: img).resizable()) : nil)
            } else {
                Text(String(item.displayName.prefix(2)))
                    .font(.system(size: size * 0.4, weight: .bold, design: .rounded))
                    .foregroundStyle(.white)
                    .frame(width: size, height: size)
                    .background(RoundedRectangle(cornerRadius: 4).fill(Color.brown.opacity(0.7)))
            }
            if item.durability >= 0 {
                GeometryReader { g in
                    VStack {
                        Spacer()
                        ZStack(alignment: .leading) {
                            Rectangle().fill(.black).frame(height: 3)
                            Rectangle().fill(Color(hue: item.durability / 3, saturation: 1, brightness: 1))
                                .frame(width: g.size.width * item.durability, height: 2)
                        }
                    }
                }
                .frame(width: size * 0.85, height: size)
                .offset(x: -size * 0.075)
            }
            if item.count > 1 {
                Text("\(item.count)")
                    .font(.system(size: max(10, size * 0.38), weight: .bold, design: .monospaced))
                    .foregroundStyle(.white)
                    .shadow(color: .black, radius: 0, x: 1, y: 1)
                    .offset(x: 2, y: 3)
            }
        }
        .frame(width: size, height: size)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(item.count > 1 ? "\(item.count) \(item.displayName)" : item.displayName)
    }
}

private struct SlotFrames: PreferenceKey {
    static var defaultValue: [Int: CGRect] = [:]
    static func reduce(value: inout [Int: CGRect], nextValue: () -> [Int: CGRect]) {
        value.merge(nextValue()) { $1 }
    }
}

/// The inventory screen: the player's inventory or an open container, with
/// direct taps on slots and an optional virtual cursor (drag anywhere to
/// move it, A to click, B to right-click), like a mouse.
struct InventoryScreen: View {
    @ObservedObject var engine: Engine
    @State private var frames: [Int: CGRect] = [:]
    @State private var cursorMode = UserDefaults.standard.bool(forKey: "virtualCursor")
    @State private var cursor = CGPoint(x: 200, y: 200)
    @State private var dragStart: CGPoint?
    @State private var shift = false
    @State private var selected: Int?
    /// The slot a game controller is on.
    @State private var padSlot: Int?

    private let cell: CGFloat = 40
    private var inv: InventoryState { engine.inventory }

    var body: some View {
        GeometryReader { geo in
            ZStack {
                Color.black.opacity(0.55)
                    .ignoresSafeArea()
                    .onTapGesture {
                        // Tapping outside the panel with an item drops it.
                        if inv.carried != nil { engine.click(slot: -999, button: 0, mode: 0) }
                    }

                VStack(spacing: 8) {
                    header
                    panel
                        .padding(10)
                        .background(RoundedRectangle(cornerRadius: 6).fill(Color(white: 0.78)))
                        .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color(white: 0.3), lineWidth: 2))
                    if let s = selected.flatMap({ inv.slots.indices.contains($0) ? inv.slots[$0] : nil }) {
                        Text(s.displayName).font(.callout.bold()).foregroundStyle(.white)
                    }
                }
                .onPreferenceChange(SlotFrames.self) { frames = $0 }

                if cursorMode { cursorLayer(in: geo) }

                // A game controller's slot, and what it's holding.
                if let slot = padSlot, let f = frames[slot] {
                    RoundedRectangle(cornerRadius: 4)
                        .stroke(Color.yellow, lineWidth: 3)
                        .frame(width: f.width + 6, height: f.height + 6)
                        .position(x: f.midX, y: f.midY)
                        .allowsHitTesting(false)
                    if let carried = inv.carried {
                        ItemView(item: carried, size: 32)
                            .position(x: f.maxX + 4, y: f.maxY + 4)
                            .allowsHitTesting(false)
                    }
                }

                if !cursorMode, let carried = inv.carried {
                    ItemView(item: carried, size: 40)
                        .position(x: geo.size.width - 60, y: 60)
                        .allowsHitTesting(false)
                }
            }
            .coordinateSpace(name: "inv")
            .onReceive(NotificationCenter.default.publisher(for: .inventoryPad)) { note in
                guard let action = note.object as? PadAction else { return }
                pad(action)
            }
        }
    }

    /// A game controller in the inventory: move between slots, pick up and
    /// put down, split, move a whole stack across.
    private func pad(_ action: PadAction) {
        switch action {
        case .move(let dx, let dy):
            guard let from = padSlot.flatMap({ frames[$0] }) else {
                // Start on the first hotbar slot (or any slot).
                padSlot = frames.keys.sorted().last.map { max($0 - 8, 0) }
                if padSlot.map({ frames[$0] == nil }) ?? true { padSlot = frames.keys.min() }
                selected = padSlot
                return
            }
            let c = CGPoint(x: from.midX, y: from.midY)
            let best = frames.filter { $0.key != padSlot }.compactMap { (key, f) -> (Int, CGFloat)? in
                let ox = f.midX - c.x, oy = f.midY - c.y
                let along = ox * CGFloat(dx) + oy * CGFloat(dy)
                guard along > 4 else { return nil }
                let across = abs(ox * CGFloat(dy)) + abs(oy * CGFloat(dx))
                return (key, along + across * 2.5)
            }.min { $0.1 < $1.1 }
            if let best {
                padSlot = best.0
                selected = best.0
            }
        case .press(let right):
            if let s = padSlot { press(s, right: right) } else if inv.carried != nil { engine.click(slot: -999, button: right ? 1 : 0, mode: 0) }
        case .quickMove:
            if let s = padSlot {
                engine.click(slot: s, button: 0, mode: 1)
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
            }
        case .drop:
            if let s = padSlot { engine.click(slot: s, button: 0, mode: 4) }
        }
    }

    private var header: some View {
        HStack {
            Text(inv.title.isEmpty ? "Inventory" : inv.title)
                .font(.headline).foregroundStyle(.white)
            Spacer()
            Toggle(isOn: $shift) { Text("Move stack") }
                .toggleStyle(.button).tint(.orange)
                .accessibilityHint("When on, a tap moves the whole stack to the other side")
            Toggle(isOn: $cursorMode) { Image(systemName: "cursorarrow") }
                .toggleStyle(.button).tint(.blue)
                .accessibilityLabel("Virtual cursor")
                .onChange(of: cursorMode) { on in UserDefaults.standard.set(on, forKey: "virtualCursor") }
            Button {
                engine.closeWindow()
            } label: {
                Image(systemName: "xmark").font(.headline.bold())
            }
            .buttonStyle(.borderedProminent).tint(.gray)
            .accessibilityLabel("Close inventory")
        }
        .frame(maxWidth: cell * 9 + 20)
    }

    // MARK: Layout per menu

    @ViewBuilder private var panel: some View {
        let own = ownSlots(inv.menu)
        VStack(alignment: .leading, spacing: 8) {
            switch inv.menu {
            case "player":
                HStack(alignment: .top, spacing: 14) {
                    VStack(spacing: 2) { ForEach(5..<9, id: \.self) { slot($0) } }
                    Spacer(minLength: 0)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Crafting").font(.caption.bold()).foregroundStyle(.black.opacity(0.7))
                        HStack(spacing: 10) {
                            grid(Array(1...4), columns: 2)
                            Image(systemName: "arrow.right").foregroundStyle(.black.opacity(0.6))
                            slot(0)
                        }
                        HStack { Text("Off hand").font(.caption).foregroundStyle(.black.opacity(0.7)); slot(45) }
                    }
                }
                playerRows(main: 9, hotbar: 36)
            case "crafting":
                HStack(spacing: 14) {
                    grid(Array(1...9), columns: 3)
                    Image(systemName: "arrow.right").foregroundStyle(.black.opacity(0.6))
                    slot(0)
                }
                playerRows(main: own, hotbar: own + 27)
            case "loom":
                HStack(alignment: .top, spacing: 14) {
                    VStack(spacing: 4) {
                        slot(0)
                        slot(1)
                        slot(2)
                    }
                    LoomPatterns(options: inv.loomOptions, chosen: inv.loomChosen, icons: engine.loomIcons) { engine.loomPick($0) }
                    Image(systemName: "arrow.right").foregroundStyle(.black.opacity(0.6)).padding(.top, 50)
                    slot(3)
                }
                playerRows(main: own, hotbar: own + 27)
            case "furnace", "blast_furnace", "smoker":
                HStack(spacing: 14) {
                    VStack(spacing: 4) {
                        slot(0)
                        FuelFlame(amount: inv.fuel)
                        slot(1)
                    }
                    CookArrow(amount: inv.progress)
                    slot(2)
                }
                playerRows(main: own, hotbar: own + 27)
            default:
                grid(Array(0..<own), columns: own == 9 && inv.menu.hasSuffix("3x3") ? 3 : (own < 9 ? own : 9))
                playerRows(main: own, hotbar: own + 27)
            }
        }
    }

    private func playerRows(main: Int, hotbar: Int) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            grid(Array(main..<(main + 27)), columns: 9)
            grid(Array(hotbar..<(hotbar + 9)), columns: 9)
        }
    }

    private func grid(_ slots: [Int], columns: Int) -> some View {
        let rows = stride(from: 0, to: slots.count, by: max(columns, 1)).map { Array(slots[$0..<min($0 + columns, slots.count)]) }
        return VStack(spacing: 2) {
            ForEach(rows, id: \.self) { row in
                HStack(spacing: 2) { ForEach(row, id: \.self) { slot($0) } }
            }
        }
    }

    private func slot(_ i: Int) -> some View {
        let item = inv.slots.indices.contains(i) ? inv.slots[i] : nil
        return ZStack {
            Rectangle().fill(Color(white: 0.55))
            Rectangle().stroke(selected == i ? Color.white : Color(white: 0.35), lineWidth: selected == i ? 2 : 1)
            if let item { ItemView(item: item, size: cell - 8) }
        }
        .frame(width: cell, height: cell)
        .contentShape(Rectangle())
        .background(GeometryReader { g in
            Color.clear.preference(key: SlotFrames.self, value: [i: g.frame(in: .named("inv"))])
        })
        .onTapGesture { press(i, right: false) }
        .onLongPressGesture(minimumDuration: 0.35) { press(i, right: true) }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(item?.displayName ?? "Empty slot")
        .accessibilityAddTraits(.isButton)
    }

    private func press(_ slot: Int, right: Bool) {
        selected = slot
        if shift && !right {
            engine.click(slot: slot, button: 0, mode: 1)
        } else {
            engine.click(slot: slot, button: right ? 1 : 0, mode: 0)
        }
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
    }

    // MARK: Virtual cursor

    private func cursorLayer(in geo: GeometryProxy) -> some View {
        ZStack {
            // Drag anywhere to move the cursor (relative, like a trackpad).
            Color.clear
                .contentShape(Rectangle())
                .gesture(DragGesture(minimumDistance: 0)
                    .onChanged { v in
                        if dragStart == nil { dragStart = cursor }
                        let start = dragStart ?? cursor
                        cursor = CGPoint(x: min(max(start.x + v.translation.width * 1.3, 0), geo.size.width),
                                         y: min(max(start.y + v.translation.height * 1.3, 0), geo.size.height))
                        selected = slotUnderCursor(in: geo)
                    }
                    .onEnded { _ in dragStart = nil })

            if let carried = inv.carried {
                ItemView(item: carried, size: 36)
                    .position(x: cursor.x + 6, y: cursor.y + 6)
                    .allowsHitTesting(false)
            }
            Image(systemName: "cursorarrow")
                .font(.system(size: 26, weight: .bold))
                .foregroundStyle(.white)
                .shadow(color: .black, radius: 1)
                .position(x: cursor.x + 8, y: cursor.y + 12)
                .allowsHitTesting(false)

            VStack(spacing: 14) {
                Spacer()
                cursorButton("A", "Click") { cursorClick(right: false, in: geo) }
                cursorButton("B", "Right click") { cursorClick(right: true, in: geo) }
            }
            .padding(.bottom, 30)
            .frame(maxWidth: .infinity, alignment: .trailing)
            .padding(.trailing, 24)
        }
    }

    private func cursorButton(_ title: String, _ label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.title2.bold())
                .foregroundStyle(.white)
                .frame(width: 60, height: 60)
                .background(Circle().fill(Color.black.opacity(0.55)))
                .overlay(Circle().stroke(.white.opacity(0.6), lineWidth: 2))
        }
        .accessibilityLabel(label)
    }

    /// The slot under the cursor (slot frames and the cursor share the
    /// screen's coordinate space).
    private func slotUnderCursor(in geo: GeometryProxy) -> Int? {
        frames.first { $0.value.insetBy(dx: -1, dy: -1).contains(cursor) }?.key
    }

    private func cursorClick(right: Bool, in geo: GeometryProxy) {
        if let s = slotUnderCursor(in: geo) {
            press(s, right: right)
        } else if inv.carried != nil {
            engine.click(slot: -999, button: right ? 1 : 0, mode: 0)
        }
    }
}

/// How many slots a menu has before the player's 36 (as the engine counts).
func ownSlots(_ menu: String) -> Int {
    switch menu {
    case "player": return 0
    case "generic_9x1", "generic_3x3", "crafter_3x3": return 9
    case "generic_9x2": return 18
    case "generic_9x3", "shulker_box": return 27
    case "generic_9x4": return 36
    case "generic_9x5": return 45
    case "generic_9x6": return 54
    case "crafting": return 10
    case "furnace", "blast_furnace", "smoker", "anvil", "smithing", "grindstone", "merchant", "cartography_table": return 3
    case "loom": return 4
    case "stonecutter", "enchantment": return 2
    case "brewing_stand", "hopper": return 5
    case "beacon", "lectern": return 1
    default: return 27
    }
}


/// A furnace's flame, filled as far as the fuel has left.
struct FuelFlame: View {
    let amount: Double

    var body: some View {
        ZStack {
            Image(systemName: "flame.fill").foregroundStyle(.black.opacity(0.25))
            if amount > 0 {
                Image(systemName: "flame.fill").foregroundStyle(.orange)
                    .mask(alignment: .bottom) {
                        GeometryReader { g in
                            Rectangle().frame(height: g.size.height * amount).frame(maxHeight: .infinity, alignment: .bottom)
                        }
                    }
            }
        }
        .font(.system(size: 20))
        .accessibilityLabel(amount > 0 ? "Burning" : "Not burning")
    }
}

/// A furnace's arrow, filled as far as the item has cooked.
struct CookArrow: View {
    let amount: Double

    var body: some View {
        ZStack(alignment: .leading) {
            Image(systemName: "arrow.right").foregroundStyle(.black.opacity(0.3))
            if amount > 0 {
                Image(systemName: "arrow.right").foregroundStyle(.white)
                    .mask(alignment: .leading) {
                        GeometryReader { g in
                            Rectangle().frame(width: g.size.width * amount)
                        }
                    }
            }
        }
        .font(.system(size: 22, weight: .bold))
        .accessibilityLabel("Cooking \(Int(max(amount, 0) * 100)) percent")
    }
}


/// What a game controller does in the inventory.
enum PadAction {
    case move(Int, Int)
    case press(right: Bool)
    case quickMove
    case drop
}

extension Notification.Name {
    static let inventoryPad = Notification.Name("OxideMCInventoryPad")
}


/// The loom's patterns to pick from (once a banner and a dye are in).
struct LoomOption: Equatable {
    let id: String
    let name: String
}

struct LoomPatterns: View {
    let options: [LoomOption]
    let chosen: String?
    var icons: [String: UIImage] = [:]
    let pick: (String) -> Void

    var body: some View {
        Group {
            if options.isEmpty {
                Text("Put in a banner and a dye")
                    .font(.caption).foregroundStyle(.black.opacity(0.6))
                    .frame(width: 190, height: 130)
            } else {
                ScrollView {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: icons.isEmpty ? 88 : 30), spacing: 4)], spacing: 4) {
                        ForEach(options, id: \.id) { o in
                            Button { pick(o.id) } label: {
                                Group {
                                    if let icon = icons[o.id] {
                                        // The pattern itself, pixel for pixel.
                                        Image(uiImage: icon).interpolation(.none).resizable()
                                            .frame(width: 20, height: 40)
                                    } else {
                                        Text(o.name)
                                            .font(.system(size: 11, weight: .semibold))
                                            .lineLimit(2)
                                            .multilineTextAlignment(.center)
                                            .frame(maxWidth: .infinity, minHeight: 30)
                                    }
                                }
                                .padding(3)
                                .background(RoundedRectangle(cornerRadius: 3).fill(o.id == chosen ? Color.orange.opacity(0.8) : Color(white: 0.62)))
                                .foregroundStyle(.black)
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(o.name)
                            .accessibilityAddTraits(o.id == chosen ? .isSelected : [])
                        }
                    }
                }
                .frame(width: 190, height: 130)
            }
        }
    }
}
