import AVFoundation

/// Plays the game's sounds (WAV files the engine prepared), several at once.
final class SoundPlayer {
    static let shared = SoundPlayer()
    private var playing: [AVAudioPlayer] = []
    private var cache: [String: Data] = [:]

    private init() {
        // Mix with other audio, and stay quiet when the ringer is off.
        try? AVAudioSession.sharedInstance().setCategory(.ambient, options: [.mixWithOthers])
        try? AVAudioSession.sharedInstance().setActive(true)
    }

    func play(path: String, volume: Float, pitch: Float) {
        guard UserDefaults.standard.object(forKey: "soundVolume") == nil || UserDefaults.standard.double(forKey: "soundVolume") > 0 else { return }
        let master = UserDefaults.standard.object(forKey: "soundVolume") == nil ? 1.0 : Float(UserDefaults.standard.double(forKey: "soundVolume"))
        playing.removeAll { !$0.isPlaying }
        guard playing.count < 24 else { return }
        let data: Data
        if let hit = cache[path] {
            data = hit
        } else {
            guard let d = try? Data(contentsOf: URL(fileURLWithPath: path)) else { return }
            if cache.count > 200 { cache.removeAll() }
            cache[path] = d
            data = d
        }
        guard let player = try? AVAudioPlayer(data: data) else { return }
        player.enableRate = true
        player.rate = pitch
        player.volume = volume * master
        player.prepareToPlay()
        player.play()
        playing.append(player)
    }
}
