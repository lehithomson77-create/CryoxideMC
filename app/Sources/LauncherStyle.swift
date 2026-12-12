// CryoxideMC launcher design system: the backdrop, the brand mark, cards, the hero button,
// the progress bar and the sidebar that switches between Play, Friends and Account.
// Liquid Glass on iOS 26 and later, materials before.
import SwiftUI
import UIKit

// MARK: Brand

enum Brand {
    static let orange = Color(red: 1.0, green: 0.55, blue: 0.10)
    static let orangeLight = Color(red: 1.0, green: 0.66, blue: 0.24)
    static let orangeDeep = Color(red: 0.93, green: 0.40, blue: 0.04)

    /// The spring used for selection changes and state changes, or a plain fade with Reduce Motion.
    static func spring(_ reduceMotion: Bool) -> Animation {
        reduceMotion ? .easeInOut(duration: 0.2) : .spring(response: 0.45, dampingFraction: 0.84)
    }
}

/// The app's logo: a black pixel gear on orange (a white gear in dark mode).
struct BrandMark: View {
    var size: CGFloat = 40

    var body: some View {
        RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
            .fill(LinearGradient(colors: [Brand.orangeLight, Brand.orangeDeep], startPoint: .topLeading, endPoint: .bottomTrailing))
            .overlay(
                Image("Gear")
                    .resizable()
                    .interpolation(.none)
                    .scaledToFit()
                    .padding(size * 0.1)
            )
            .overlay(
                RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
                    .strokeBorder(Color.white.opacity(0.22), lineWidth: max(0.5, size / 80))
            )
            .frame(width: size, height: size)
            .shadow(color: Brand.orange.opacity(0.35), radius: size * 0.18, y: size * 0.06)
            .accessibilityHidden(true)
    }
}

// MARK: Backdrop

/// A calm grouped background with a warm glow and a faint scatter of pixels.
struct LauncherBackdrop: View {
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        ZStack {
            Color(.systemGroupedBackground)
            RadialGradient(colors: [Brand.orange.opacity(scheme == .dark ? 0.22 : 0.17), .clear],
                           center: UnitPoint(x: 0.78, y: -0.1), startRadius: 0, endRadius: 560)
            RadialGradient(colors: [Brand.orangeDeep.opacity(scheme == .dark ? 0.12 : 0.07), .clear],
                           center: UnitPoint(x: 0.05, y: 1.1), startRadius: 0, endRadius: 420)
            PixelScatter()
                .opacity(scheme == .dark ? 0.10 : 0.07)
        }
        .ignoresSafeArea()
        .accessibilityHidden(true)
    }
}

/// Deterministic little squares drifting from the top-right corner: a quiet voxel nod.
private struct PixelScatter: View {
    var body: some View {
        Canvas { context, size in
            var seed: UInt64 = 0x9E37_79B9_7F4A_7C15
            func next() -> Double {
                seed = seed &* 6364136223846793005 &+ 1442695040888963407
                return Double(seed >> 33) / Double(1 << 31)
            }
            let cell: CGFloat = 9
            for _ in 0..<70 {
                let x = CGFloat(next()), y = CGFloat(next())
                // Denser toward the top-right.
                let px = size.width * (1 - x * x * 0.75)
                let py = size.height * (y * y * 0.8)
                let snapped = CGRect(x: (px / cell).rounded() * cell, y: (py / cell).rounded() * cell,
                                     width: cell - 2, height: cell - 2)
                context.fill(Path(snapped), with: .color(Brand.orange.opacity(0.3 + next() * 0.7)))
            }
        }
    }
}

// MARK: Surfaces

extension View {
    /// Liquid Glass on iOS 26, a material before.
    @ViewBuilder func glassPanel<S: Shape>(_ shape: S) -> some View {
        if #available(iOS 26.0, *) {
            self.glassEffect(.regular, in: shape)
        } else {
            self
                .background(.regularMaterial, in: shape)
                .overlay(shape.stroke(Color.primary.opacity(0.07), lineWidth: 1))
                .shadow(color: .black.opacity(0.06), radius: 12, y: 4)
        }
    }

    /// A content card: solid, softly outlined, optionally tinted.
    func launcherCard(tint: Color? = nil, radius: CGFloat = 20, padding: CGFloat = 14) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        return self
            .padding(padding)
            .background {
                ZStack {
                    shape.fill(Color(.secondarySystemGroupedBackground))
                    if let tint { shape.fill(tint.opacity(0.10)) }
                }
            }
            .overlay(shape.strokeBorder((tint ?? .primary).opacity(tint == nil ? 0.06 : 0.28), lineWidth: 1))
    }
}

/// An SF Symbol in a tinted rounded square, for card rows.
struct IconTile: View {
    let symbol: String
    var color: Color = Brand.orange
    var size: CGFloat = 40

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: size * 0.46, weight: .semibold))
            .foregroundStyle(color)
            .frame(width: size, height: size)
            .background(color.opacity(0.14), in: RoundedRectangle(cornerRadius: size * 0.28, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// A page's large title and a line under it.
struct PageHeader: View {
    let title: String
    var subtitle: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
                .font(.system(.title, design: .rounded).weight(.bold))
            if let subtitle {
                Text(subtitle)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

// MARK: Hero button

/// The big call to action (Start, Set up…): Liquid Glass on iOS 26, an orange capsule before.
struct HeroButton: View {
    let title: String
    var symbol: String?
    var busy = false
    let action: () -> Void

    var body: some View {
        let button = Button {
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
            action()
        } label: {
            HStack(spacing: 10) {
                if busy {
                    ProgressView().tint(.white)
                } else if let symbol {
                    Image(systemName: symbol).font(.title3.weight(.bold))
                }
                Text(title)
                    .font(.title3.weight(.bold))
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
            }
            .padding(.horizontal, 30)
            .padding(.vertical, 9)
            .frame(minWidth: 230)
        }
        .buttonBorderShape(.capsule)
        .controlSize(.large)
        .tint(Brand.orange)

        if #available(iOS 26.0, *) {
            button.buttonStyle(.glassProminent)
        } else {
            button.buttonStyle(HeroCapsuleStyle())
        }
    }
}

private struct HeroCapsuleStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(.white)
            .padding(.vertical, 4)
            .background(
                Capsule().fill(LinearGradient(colors: [Brand.orangeLight, Brand.orangeDeep], startPoint: .top, endPoint: .bottom))
            )
            .overlay(Capsule().strokeBorder(Color.white.opacity(0.25), lineWidth: 1))
            .shadow(color: Brand.orange.opacity(isEnabled ? 0.45 : 0), radius: 14, y: 6)
            .scaleEffect(configuration.isPressed ? 0.96 : 1)
            .opacity(isEnabled ? 1 : 0.6)
            .animation(.spring(response: 0.3, dampingFraction: 0.6), value: configuration.isPressed)
    }
}

// MARK: Progress

/// A rounded progress bar that glides to each new value, with a soft sheen while it works.
struct SmoothProgressBar: View {
    let value: Double
    var height: CGFloat = 10
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var sheen = false

    var body: some View {
        GeometryReader { geo in
            let fraction = min(max(value, 0), 1)
            ZStack(alignment: .leading) {
                Capsule().fill(Color.primary.opacity(0.08))
                Capsule()
                    .fill(LinearGradient(colors: [Brand.orangeLight, Brand.orangeDeep], startPoint: .leading, endPoint: .trailing))
                    .frame(width: max(height, geo.size.width * fraction))
                    .overlay {
                        if !reduceMotion {
                            LinearGradient(colors: [.clear, .white.opacity(0.45), .clear], startPoint: .leading, endPoint: .trailing)
                                .frame(width: 60)
                                .offset(x: sheen ? geo.size.width : -60)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                    .clipShape(Capsule())
            }
        }
        .frame(height: height)
        .animation(.easeOut(duration: 0.45), value: value)
        .onAppear {
            guard !reduceMotion else { return }
            withAnimation(.linear(duration: 1.6).repeatForever(autoreverses: false)) { sheen = true }
        }
        .accessibilityElement()
        .accessibilityLabel("Progress")
        .accessibilityValue("\(Int(min(max(value, 0), 1) * 100)) percent")
    }
}

/// The brand mark with a progress ring around it, and a gentle float when idle.
struct HeroEmblem: View {
    /// nil: no ring.
    let progress: Double?
    var size: CGFloat = 96
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var floating = false

    var body: some View {
        ZStack {
            Circle()
                .fill(RadialGradient(colors: [Brand.orange.opacity(0.35), .clear], center: .center, startRadius: 0, endRadius: size * 0.85))
                .frame(width: size * 1.7, height: size * 1.7)
            if let progress {
                Circle()
                    .stroke(Color.primary.opacity(0.08), lineWidth: 6)
                    .frame(width: size * 1.28, height: size * 1.28)
                Circle()
                    .trim(from: 0, to: min(max(progress, 0.005), 1))
                    .stroke(LinearGradient(colors: [Brand.orangeLight, Brand.orangeDeep], startPoint: .top, endPoint: .bottom),
                            style: StrokeStyle(lineWidth: 6, lineCap: .round))
                    .rotationEffect(.degrees(-90))
                    .frame(width: size * 1.28, height: size * 1.28)
                    .animation(.easeOut(duration: 0.5), value: progress)
                    .transition(.scale(scale: 0.85).combined(with: .opacity))
            }
            BrandMark(size: size)
                .offset(y: floating && progress == nil ? -4 : 0)
        }
        .frame(width: size * 1.36, height: size * 1.36)
        .onAppear {
            guard !reduceMotion else { return }
            withAnimation(.easeInOut(duration: 2.6).repeatForever(autoreverses: true)) { floating = true }
        }
        .accessibilityHidden(true)
    }
}

// MARK: Navigation

enum LauncherSection: String, CaseIterable, Identifiable {
    case play, friends, account
    var id: String { rawValue }

    var title: String {
        switch self {
        case .play: return "Play"
        case .friends: return "Friends"
        case .account: return "Account"
        }
    }

    var symbol: String {
        switch self {
        case .play: return "play.fill"
        case .friends: return "person.2.fill"
        case .account: return "person.crop.circle.fill"
        }
    }
}

private struct OpenLauncherSectionKey: EnvironmentKey {
    static let defaultValue: (LauncherSection) -> Void = { _ in }
}

extension EnvironmentValues {
    /// Switches the launcher to another section (for "go to Account" links).
    var openLauncherSection: (LauncherSection) -> Void {
        get { self[OpenLauncherSectionKey.self] }
        set { self[OpenLauncherSectionKey.self] = newValue }
    }
}

/// The glass sidebar: the brand, Play / Friends / Account, and the gear for Settings.
/// An icon rail on iPhone, a full sidebar with labels on wider screens.
struct LauncherSidebar: View {
    @Binding var selection: LauncherSection
    @Binding var settingsOpen: Bool
    let compact: Bool
    @ObservedObject private var account = AccountModel.shared
    @ObservedObject private var friends = FriendsModel.shared
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Namespace private var highlight

    var body: some View {
        VStack(spacing: compact ? 4 : 6) {
            header
            ForEach(LauncherSection.allCases) { item in
                row(item)
            }
            Spacer(minLength: 6)
            settingsButton
        }
        .padding(.vertical, 12)
        .padding(.horizontal, compact ? 6 : 10)
        .frame(width: compact ? 76 : 214)
        .frame(maxHeight: .infinity)
        .glassPanel(RoundedRectangle(cornerRadius: compact ? 24 : 26, style: .continuous))
        .padding(.vertical, 10)
        .padding(.leading, 10)
    }

    @ViewBuilder private var header: some View {
        if compact {
            BrandMark(size: 38).padding(.bottom, 8)
        } else {
            HStack(spacing: 10) {
                BrandMark(size: 36)
                VStack(alignment: .leading, spacing: 1) {
                    Text("CryoxideMC").font(.headline.weight(.bold))
                    Text("Java Edition 26.3").font(.caption2).foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 6)
            .padding(.bottom, 10)
        }
    }

    private func badgeCount(_ item: LauncherSection) -> Int {
        item == .friends ? friends.requests.count + friends.invites.count : 0
    }

    @ViewBuilder private func icon(_ item: LauncherSection, size: CGFloat) -> some View {
        if item == .account, let name = account.name {
            PlayerAvatarView(identifier: account.uuid ?? name, size: size + 2)
        } else {
            Image(systemName: item.symbol)
                .font(.system(size: size * 0.82, weight: .semibold))
                .frame(width: size + 2, height: size + 2)
        }
    }

    private func row(_ item: LauncherSection) -> some View {
        let selected = selection == item
        let badge = badgeCount(item)
        return Button {
            guard selection != item else { return }
            UISelectionFeedbackGenerator().selectionChanged()
            withAnimation(Brand.spring(reduceMotion)) { selection = item }
        } label: {
            Group {
                if compact {
                    VStack(spacing: 3) {
                        icon(item, size: 20)
                        Text(item.title)
                            .font(.system(size: 10, weight: .semibold))
                            .lineLimit(1)
                            .minimumScaleFactor(0.7)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 7)
                    .overlay(alignment: .topTrailing) {
                        if badge > 0 {
                            Circle().fill(Color.red).frame(width: 9, height: 9).offset(x: -10, y: 5)
                        }
                    }
                } else {
                    HStack(spacing: 12) {
                        icon(item, size: 20)
                        Text(item.title).font(.body.weight(selected ? .semibold : .medium))
                        Spacer(minLength: 0)
                        if badge > 0 {
                            Text("\(badge)")
                                .font(.caption2.weight(.bold).monospacedDigit())
                                .foregroundStyle(.white)
                                .padding(.horizontal, 7)
                                .padding(.vertical, 2)
                                .background(Color.red, in: Capsule())
                        }
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                }
            }
            .foregroundStyle(selected ? Brand.orange : Color.primary.opacity(0.72))
            .background {
                if selected {
                    RoundedRectangle(cornerRadius: compact ? 16 : 13, style: .continuous)
                        .fill(Brand.orange.opacity(0.16))
                        .matchedGeometryEffect(id: "selection", in: highlight)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(badge > 0 ? "\(item.title), \(badge) new" : item.title)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private var settingsButton: some View {
        Button {
            settingsOpen = true
        } label: {
            Group {
                if compact {
                    Image(systemName: "gearshape.fill")
                        .font(.system(size: 18, weight: .semibold))
                        .frame(width: 44, height: 44)
                } else {
                    HStack(spacing: 12) {
                        Image(systemName: "gearshape.fill").font(.system(size: 16, weight: .semibold)).frame(width: 22)
                        Text("Settings").font(.body.weight(.medium))
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                }
            }
            .foregroundStyle(Color.primary.opacity(0.72))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Settings")
    }
}
