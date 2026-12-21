// Zero-copy BincodeDeserializer override for Domovoi Apple clients.
// Applied automatically by `just mac-typegen` from `tools/apple-serde/`.

import Foundation

public class BincodeDeserializer: BinaryDeserializer {
    public let MAX_LENGTH: Int = 1 << 31 - 1

    public init(data: Data) {
        super.init(data: data, maxContainerDepth: Int.max)
    }

    public init(input: [UInt8]) {
        super.init(data: Data(input), maxContainerDepth: Int.max)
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
