// Zero-copy BinarySerializer override for Domovoi Apple clients.
// Applied automatically by `just mac-typegen` from `tools/apple-serde/`.

import Foundation

public class BinarySerializer: Serializer {
    var output: [UInt8]
    private var containerDepthBudget: Int

    public init(maxContainerDepth: Int) {
        output = []
        output.reserveCapacity(128)
        containerDepthBudget = maxContainerDepth
    }

    public func increase_container_depth() throws {
        if containerDepthBudget == 0 {
            throw SerializationError.invalidValue(issue: "Exceeded maximum container depth")
        }
        containerDepthBudget -= 1
    }

    public func decrease_container_depth() {
        containerDepthBudget += 1
    }

    public func serialize_char(value _: Character) throws {
        throw SerializationError.invalidValue(issue: "Not implemented: char serialization")
    }

    public func serialize_f32(value: Float) throws {
        throw SerializationError.invalidValue(issue: "Not implemented: f32 serialization")
    }

    public func serialize_f64(value: Double) throws {
        throw SerializationError.invalidValue(issue: "Not implemented: f64 serialization")
    }

    public func get_bytes() -> [UInt8] {
        output
    }

    public func serialize_str(value: String) throws {
        var str = value
        try str.withUTF8 { bytes in
            try serialize_len(value: bytes.count)
            output.append(contentsOf: bytes)
        }
    }

    public func serialize_bytes(value: [UInt8]) throws {
        try serialize_len(value: value.count)
        output.append(contentsOf: value)
    }

    @inline(__always)
    public func serialize_bool(value: Bool) throws {
        output.append(value ? 1 : 0)
    }

    public func serialize_unit(value _: ()) throws {}

    @inline(__always)
    func writeByte(_ value: UInt8) {
        output.append(value)
    }

    @inline(__always)
    public func serialize_u8(value: UInt8) throws {
        output.append(value)
    }

    @inline(__always)
    public func serialize_u16(value: UInt16) throws {
        var le = value.littleEndian
        withUnsafeBytes(of: &le) { output.append(contentsOf: $0) }
    }

    @inline(__always)
    public func serialize_u32(value: UInt32) throws {
        var le = value.littleEndian
        withUnsafeBytes(of: &le) { output.append(contentsOf: $0) }
    }

    @inline(__always)
    public func serialize_u64(value: UInt64) throws {
        var le = value.littleEndian
        withUnsafeBytes(of: &le) { output.append(contentsOf: $0) }
    }

    public func serialize_u128(value: UInt128) throws {
        try serialize_u64(value: value.low)
        try serialize_u64(value: value.high)
    }

    @inline(__always)
    public func serialize_i8(value: Int8) throws {
        output.append(UInt8(bitPattern: value))
    }

    @inline(__always)
    public func serialize_i16(value: Int16) throws {
        try serialize_u16(value: UInt16(bitPattern: value))
    }

    @inline(__always)
    public func serialize_i32(value: Int32) throws {
        try serialize_u32(value: UInt32(bitPattern: value))
    }

    @inline(__always)
    public func serialize_i64(value: Int64) throws {
        try serialize_u64(value: UInt64(bitPattern: value))
    }

    public func serialize_i128(value: Int128) throws {
        try serialize_u64(value: value.low)
        try serialize_i64(value: value.high)
    }

    public func serialize_len(value _: Int) throws {
        assertionFailure("Not implemented")
    }

    public func serialize_variant_index(value _: UInt32) throws {
        assertionFailure("Not implemented")
    }

    @inline(__always)
    public func serialize_option_tag(value: Bool) throws {
        output.append(value ? 1 : 0)
    }

    public func get_buffer_offset() -> Int {
        output.count
    }

    public func sort_map_entries(offsets _: [Int]) {
        assertionFailure("Not implemented")
    }
}
