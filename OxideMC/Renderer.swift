import MetalKit
import simd

/// Draws the world: one vertex and index buffer per 16×16×16 section, with
/// opaque blocks first, then water and glass blended on top, and fog at the
/// edge of the loaded area.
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

    static let sky = SIMD4<Float>(0.53, 0.74, 0.95, 1)
    static let renderDistance: Double = 8 * 16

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
        dw.depthCompareFunction = .less
        dw.isDepthWriteEnabled = true
        let dr = MTLDepthStencilDescriptor()
        dr.depthCompareFunction = .less
        dr.isDepthWriteEnabled = false
        guard let w = device.makeDepthStencilState(descriptor: dw),
              let r = device.makeDepthStencilState(descriptor: dr) else { return nil }
        depthWrite = w
        depthRead = r
        super.init()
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
                  let vb = device.makeBuffer(bytes: vptr, length: Int(mesh.vertex_count) * 16, options: .storageModeShared),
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
            var uniforms = Uniforms(viewProj: simd_float4x4(columns: (cols[0], cols[1], cols[2], cols[3])),
                                    fogColor: Self.sky,
                                    fog: SIMD4<Float>(Float(Self.renderDistance * 0.6), Float(Self.renderDistance), 0, 0))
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

            enc.setRenderPipelineState(opaquePipeline)
            enc.setDepthStencilState(depthWrite)
            for (s, _) in visible where s.opaqueCount > 0 {
                var offset = SIMD4<Float>(Float(s.origin.x - camera.x), Float(s.origin.y - camera.y), Float(s.origin.z - camera.z), 0)
                enc.setVertexBuffer(s.vertices, offset: 0, index: 0)
                enc.setVertexBytes(&offset, length: MemoryLayout<SIMD4<Float>>.stride, index: 2)
                enc.drawIndexedPrimitives(type: .triangle, indexCount: s.opaqueCount, indexType: .uint32,
                                          indexBuffer: s.indices, indexBufferOffset: 0)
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
        }
        enc.endEncoding()
        commands.present(drawable)
        commands.commit()
    }
}
