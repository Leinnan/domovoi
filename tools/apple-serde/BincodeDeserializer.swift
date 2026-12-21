// Zero-copy BincodeDeserializer override for Domovoi Apple clients.
// Applied automatically by `just mac-typegen` from `tools/apple-serde/`.

import Foundation

public class BincodeDeserializer: BinaryDeserializer {
    public let MAX_LENGTH: Int = 1 << 31 - 1

    public init(data: Data) {
        super.init(data: data, maxContainerDepth: Int.max)
    }

    public init(unsafeBuffer: UnsafeBufferPointer<UInt8>) {
        super.init(unsafeBuffer: unsafeBuffer, maxContainerDepth: Int.max)
    }

    public init(input: [UInt8]) {
        super.init(data: Data(input), maxContainerDepth: Int.max)
    }

    /// Pins `data` once for the entire decode, eliminating per-field `withUnsafeBytes` closures.
    public static func withData<R>(_ data: Data, _ body: (BincodeDeserializer) throws -> R) rethrows -> R {
        try data.withUnsafeBytes { raw in
            let buffer = UnsafeBufferPointer(
                start: raw.baseAddress?.assumingMemoryBound(to: UInt8.self),
                count: raw.count
            )
            let deserializer = BincodeDeserializer(unsafeBuffer: buffer)
            return try body(deserializer)
        }
    }

    @inline(__always)
    override public func deserialize_len() throws -> Int {
        let value = try deserialize_i64()
        if value < 0 || value > MAX_LENGTH {
            throw DeserializationError.invalidInput(issue: "Incorrect length value")
        }
        return Int(value)
    }

    override public func deserialize_f32() throws -> Float {
        let num = try deserialize_u32()
        return Float(bitPattern: num)
    }

    override public func deserialize_f64() throws -> Double {
        let num = try deserialize_u64()
        return Double(bitPattern: num)
    }

    @inline(__always)
    override public func deserialize_variant_index() throws -> UInt32 {
        try deserialize_u32()
    }
}
