import MetalKit
import simd

/// Draws the world: one vertex and index buffer per 16×16×16 section, with
/// solid and cut-out blocks first, then water and glass blended on top, fog
/// at the edge of the loaded area, and an outline on the aimed-at block.
/// Textures come from the engine's atlas (the game's own, once downloaded;
/// plain white until then, so blocks show their flat colours).
final class Renderer: NSObject, MTKViewDelegate {
    private struct Uniforms {
        var viewProj: simd_float4x4
        var fogColor: SIMD4<Float>
        var fog: SIMD4<Float>
    }

    private struct SectionMesh {
        let vertices: MTLBuffer
        let indices: MTLBuffer
        let opaqueCount: Int
        let totalCount: Int
        let origin: SIMD3<Double>
    }

    private let device: MTLDevice
    private let queue: MTLCommandQueue
    private let opaquePipeline: MTLRenderPipelineState
    private let blendPipeline: MTLRenderPipelineState
    private let depthWrite: MTLDepthStencilState
    private let depthRead: MTLDepthStencilState
    private var sections: [SIMD3<Int32>: SectionMesh] = [:]
    private var aspect: Float = 1
    private var reportedReady = false
    private var atlas: MTLTexture
    private var atlasVersion: UInt64 = 0

    /// Bytes per vertex: must match oxide-core's world::mesh::Vertex.
    static let vertexSize = 24

    static let sky = SIMD4<Float>(0.53, 0.74, 0.95, 1)
    /// How far to draw, in blocks (the render distance setting, in chunks).
    static var renderDistance: Double {
        let chunks = UserDefaults.standard.integer(forKey: "renderDistance")
        return Double(chunks == 0 ? 8 : chunks) * 16
    }

    init?(view: MTKView) {
        guard let device = view.device ?? MTLCreateSystemDefaultDevice(),
              let queue = device.makeCommandQueue(),
              let library = device.makeDefaultLibrary() else { return nil }
        self.device = device
        self.queue = queue
        view.device = device
        view.colorPixelFormat = .bgra8Unorm
        view.depthStencilPixelFormat = .depth32Float
        view.clearColor = MTLClearColor(red: Double(Self.sky.x), green: Double(Self.sky.y), blue: Double(Self.sky.z), alpha: 1)
        view.preferredFramesPerSecond = 60

        let desc = MTLRenderPipelineDescriptor()
        desc.vertexFunction = library.makeFunction(name: "chunk_vertex")
        desc.fragmentFunction = library.makeFunction(name: "chunk_fragment")
        desc.colorAttachments[0].pixelFormat = view.colorPixelFormat
        desc.depthAttachmentPixelFormat = view.depthStencilPixelFormat
        guard let opaque = try? device.makeRenderPipelineState(descriptor: desc) else { return nil }
        desc.fragmentFunction = library.makeFunction(name: "chunk_fragment_blend")
        let blend = desc.colorAttachments[0]!
        blend.isBlendingEnabled = true
        blend.rgbBlendOperation = .add
        blend.alphaBlendOperation = .add
        blend.sourceRGBBlendFactor = .sourceAlpha
        blend.sourceAlphaBlendFactor = .one
        blend.destinationRGBBlendFactor = .oneMinusSourceAlpha
        blend.destinationAlphaBlendFactor = .oneMinusSourceAlpha
        guard let blended = try? device.makeRenderPipelineState(descriptor: desc) else { return nil }
        opaquePipeline = opaque
        blendPipeline = blended

        let dw = MTLDepthStencilDescriptor()
        // Less-or-equal: a grass block's tinted side overlay sits exactly on
        // its dirt side and must win.
        dw.depthCompareFunction = .lessEqual
        dw.isDepthWriteEnabled = true
        let dr = MTLDepthStencilDescriptor()
        dr.depthCompareFunction = .lessEqual
        dr.isDepthWriteEnabled = false
        guard let w = device.makeDepthStencilState(descriptor: dw),
              let r = device.makeDepthStencilState(descriptor: dr) else { return nil }
        depthWrite = w
        depthRead = r
        let td = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .rgba8Unorm, width: 16, height: 16, mipmapped: false)
        guard let white = device.makeTexture(descriptor: td) else { return nil }
        let bytes = [UInt8](repeating: 255, count: 16 * 16 * 4)
        white.replace(region: MTLRegionMake2D(0, 0, 16, 16), mipmapLevel: 0, withBytes: bytes, bytesPerRow: 64)
        atlas = white
        super.init()
    }

    /// Picks up the engine's atlas when it arrives or changes.
    private func pullAtlas() {
        var w: UInt32 = 0, h: UInt32 = 0
        var px: UnsafePointer<UInt8>? = nil
        let version = oxide_atlas(atlasVersion, &w, &h, &px)
        guard version != 0, version != atlasVersion, let px, w > 0, h > 0 else { return }
        let td = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .rgba8Unorm, width: Int(w), height: Int(h), mipmapped: false)
        guard let tex = device.makeTexture(descriptor: td) else { return }
        tex.replace(region: MTLRegionMake2D(0, 0, Int(w), Int(h)), mipmapLevel: 0, withBytes: px, bytesPerRow: Int(w) * 4)
        atlas = tex
        atlasVersion = version
    }

    /// The 12 edges of the aimed-at block, slightly enlarged, as line vertices.
    private func outline(camera: SIMD3<Double>) -> [UInt8]? {
        var pos = [Int32](repeating: 0, count: 3)
        guard oxide_target(&pos) == 1 else { return nil }
        let e = 0.002
        let lo = SIMD3<Double>(Double(pos[0]) - e, Double(pos[1]) - e, Double(pos[2]) - e) - camera
        let hi = lo + SIMD3<Double>(repeating: 1 + 2 * e)
        let c = [SIMD3(lo.x, lo.y, lo.z), SIMD3(hi.x, lo.y, lo.z), SIMD3(hi.x, lo.y, hi.z), SIMD3(lo.x, lo.y, hi.z),
                 SIMD3(lo.x, hi.y, lo.z), SIMD3(hi.x, hi.y, lo.z), SIMD3(hi.x, hi.y, hi.z), SIMD3(lo.x, hi.y, hi.z)]
        let edges = [(0, 1), (1, 2), (2, 3), (3, 0), (4, 5), (5, 6), (6, 7), (7, 4), (0, 4), (1, 5), (2, 6), (3, 7)]
        var out: [UInt8] = []
        out.reserveCapacity(edges.count * 2 * Self.vertexSize)
        func push(_ p: SIMD3<Double>) {
            for v in [Float(p.x), Float(p.y), Float(p.z)] {
                withUnsafeBytes(of: v.bitPattern.littleEndian) { out.append(contentsOf: $0) }
            }
            out.append(contentsOf: [1, 0, 1, 0])        // uv inside the white slot
            out.append(contentsOf: [0, 0, 0, 150])      // translucent black
            out.append(contentsOf: [15, 15, 0, 0])      // fully lit
        }
        for (a, b) in edges {
            push(c[a])
            push(c[b])
        }
        return out
    }

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {
        aspect = Float(size.width / max(size.height, 1))
    }

    /// Copies new meshes from the engine into GPU buffers (a few per frame).
    private func pullMeshes(limit: Int) {
        var mesh = OxideMesh()
        var count = 0
        while count < limit, oxide_next_mesh(&mesh) == 1 {
            count += 1
            defer { oxide_free_mesh(mesh.handle) }
            if mesh.clear_all != 0 {
                sections.removeAll()
                reportedReady = false
                continue
            }
            let key = SIMD3<Int32>(mesh.x, mesh.y, mesh.z)
            guard mesh.index_count > 0, mesh.vertex_count > 0,
                  let vptr = mesh.vertices, let iptr = mesh.indices,
                  let vb = device.makeBuffer(bytes: vptr, length: Int(mesh.vertex_count) * Self.vertexSize, options: .storageModeShared),
                  let ib = device.makeBuffer(bytes: iptr, length: Int(mesh.index_count) * 4, options: .storageModeShared) else {
                sections[key] = nil
                continue
            }
            sections[key] = SectionMesh(vertices: vb, indices: ib,
                                        opaqueCount: Int(mesh.opaque_index_count),
                                        totalCount: Int(mesh.index_count),
                                        origin: SIMD3<Double>(Double(mesh.x), Double(mesh.y), Double(mesh.z)))
        }
    }

    func draw(in view: MTKView) {
        pullAtlas()
        pullMeshes(limit: 48)
        var matrix = [Float](repeating: 0, count: 16)
        var eye = [Double](repeating: 0, count: 3)
        let placed = matrix.withUnsafeMutableBufferPointer { m in
            eye.withUnsafeMutableBufferPointer { e in
                oxide_camera(aspect, m.baseAddress, e.baseAddress)
            }
        }
        guard let pass = view.currentRenderPassDescriptor,
              let drawable = view.currentDrawable,
              let commands = queue.makeCommandBuffer(),
              let enc = commands.makeRenderCommandEncoder(descriptor: pass) else { return }

        if placed == 1 {
            if !reportedReady {
                reportedReady = true
                DispatchQueue.main.async { Engine.shared.worldReady = true }
            }
            let cols = (0..<4).map { c in SIMD4<Float>(matrix[c * 4], matrix[c * 4 + 1], matrix[c * 4 + 2], matrix[c * 4 + 3]) }
            // Each dimension has its own sky, fog and glow.
            let dimension = oxide_dimension()
            var daylight = oxide_daylight()
            var sky = SIMD4<Float>(Self.sky.x * daylight, Self.sky.y * daylight, Self.sky.z * max(daylight, 0.35), 1)
            var fogNear = Float(Self.renderDistance * 0.6), fogFar = Float(Self.renderDistance)
            var glow: Float = 0
            if dimension == 1 {
                // The Nether: red haze close in, no sun.
                sky = SIMD4<Float>(0.20, 0.03, 0.03, 1)
                daylight = 1
                glow = 0.32
                fogNear = Float(Self.renderDistance * 0.2)
                fogFar = Float(Self.renderDistance * 0.75)
            } else if dimension == 2 {
                // The End: a dark, still sky.
                sky = SIMD4<Float>(0.07, 0.05, 0.09, 1)
                daylight = 0.55
                glow = 0.35
            }
            view.clearColor = MTLClearColor(red: Double(sky.x), green: Double(sky.y), blue: Double(sky.z), alpha: 1)
            var uniforms = Uniforms(viewProj: simd_float4x4(columns: (cols[0], cols[1], cols[2], cols[3])),
                                    fogColor: sky,
                                    fog: SIMD4<Float>(fogNear, fogFar, daylight, glow))
            let camera = SIMD3<Double>(eye[0], eye[1], eye[2])
            let limit = Self.renderDistance + 24
            var visible: [(SectionMesh, Double)] = []
            visible.reserveCapacity(sections.count)
            for s in sections.values {
                let dx = s.origin.x + 8 - camera.x
                let dz = s.origin.z + 8 - camera.z
                let d = (dx * dx + dz * dz).squareRoot()
                if d < limit { visible.append((s, d)) }
            }

            enc.setCullMode(.none)
            enc.setVertexBytes(&uniforms, length: MemoryLayout<Uniforms>.stride, index: 1)
            enc.setFragmentBytes(&uniforms, length: MemoryLayout<Uniforms>.stride, index: 0)
            enc.setFragmentTexture(atlas, index: 0)

            enc.setRenderPipelineState(opaquePipeline)
            enc.setDepthStencilState(depthWrite)
            for (s, _) in visible where s.opaqueCount > 0 {
                var offset = SIMD4<Float>(Float(s.origin.x - camera.x), Float(s.origin.y - camera.y), Float(s.origin.z - camera.z), 0)
                enc.setVertexBuffer(s.vertices, offset: 0, index: 0)
                enc.setVertexBytes(&offset, length: MemoryLayout<SIMD4<Float>>.stride, index: 2)
                enc.drawIndexedPrimitives(type: .triangle, indexCount: s.opaqueCount, indexType: .uint32,
                                          indexBuffer: s.indices, indexBufferOffset: 0)
            }

            // Mobs, players and dropped items.
            var evp: UnsafePointer<UInt8>? = nil
            let ecount = Int(oxide_entity_mesh(&evp))
            if ecount > 0, let evp,
               let eb = device.makeBuffer(bytes: evp, length: ecount * Self.vertexSize, options: .storageModeShared) {
                var zero = SIMD4<Float>(0, 0, 0, 0)
                enc.setVertexBuffer(eb, offset: 0, index: 0)
                enc.setVertexBytes(&zero, length: MemoryLayout<SIMD4<Float>>.stride, index: 2)
                enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: ecount)
            }

            enc.setRenderPipelineState(blendPipeline)
            enc.setDepthStencilState(depthRead)
            for (s, _) in visible.sorted(by: { $0.1 > $1.1 }) where s.totalCount > s.opaqueCount {
                var offset = SIMD4<Float>(Float(s.origin.x - camera.x), Float(s.origin.y - camera.y), Float(s.origin.z - camera.z), 0)
                enc.setVertexBuffer(s.vertices, offset: 0, index: 0)
                enc.setVertexBytes(&offset, length: MemoryLayout<SIMD4<Float>>.stride, index: 2)
                enc.drawIndexedPrimitives(type: .triangle, indexCount: s.totalCount - s.opaqueCount, indexType: .uint32,
                                          indexBuffer: s.indices, indexBufferOffset: s.opaqueCount * 4)
            }

            if let lines = outline(camera: camera), let lb = device.makeBuffer(bytes: lines, length: lines.count, options: .storageModeShared) {
                var zero = SIMD4<Float>(0, 0, 0, 0)
                enc.setVertexBuffer(lb, offset: 0, index: 0)
                enc.setVertexBytes(&zero, length: MemoryLayout<SIMD4<Float>>.stride, index: 2)
                enc.drawPrimitives(type: .line, vertexStart: 0, vertexCount: lines.count / Self.vertexSize)
            }
        }
        enc.endEncoding()
        commands.present(drawable)
        commands.commit()
    }
}
