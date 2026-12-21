// Zero-copy BinaryDeserializer override for Domovoi Apple clients.
// Applied automatically by `just mac-typegen` from `tools/apple-serde/`.

import Foundation

public class BinaryDeserializer: Deserializer {
    private let data: Data?
    private var pinnedBase: UnsafePointer<UInt8>?
    private let byteCount: Int
    private var location: Int
    private var containerDepthBudget: Int

    public init(data: Data, maxContainerDepth: Int) {
        self.data = data
        self.pinnedBase = nil
        self.byteCount = data.count
        self.location = 0
        self.containerDepthBudget = maxContainerDepth
    }

    public init(unsafeBuffer: UnsafeBufferPointer<UInt8>, maxContainerDepth: Int) {
        self.data = nil
        self.pinnedBase = unsafeBuffer.baseAddress
        self.byteCount = unsafeBuffer.count
        self.location = 0
        self.containerDepthBudget = maxContainerDepth
    }

    public convenience init(input: [UInt8], maxContainerDepth: Int) {
        self.init(data: Data(input), maxContainerDepth: maxContainerDepth)
    }

    public func deserialize_len() throws -> Int {
        assertionFailure("Not implemented")
        return 0
    }

    public func deserialize_variant_index() throws -> UInt32 {
        assertionFailure("Not implemented")
        return 0
    }

    public func deserialize_char() throws -> Character {
        throw DeserializationError.invalidInput(issue: "Not implemented: char deserialization")
    }

    public func deserialize_f32() throws -> Float {
        throw DeserializationError.invalidInput(issue: "Not implemented: f32 deserialization")
    }

    public func deserialize_f64() throws -> Double {
        throw DeserializationError.invalidInput(issue: "Not implemented: f64 deserialization")
    }

    public func increase_container_depth() throws {
        if containerDepthBudget == 0 {
            throw DeserializationError.invalidInput(issue: "Exceeded maximum container depth")
        }
        containerDepthBudget -= 1
    }

    public func decrease_container_depth() {
        containerDepthBudget += 1
    }

    @inline(__always)
    private func readFixed<T: FixedWidthInteger>(_ type: T.Type) throws -> T {
        let size = MemoryLayout<T>.size
        let end = location + size
        guard end <= byteCount else {
            throw DeserializationError.invalidInput(issue: "Input is too small")
        }
        let start = location
        location = end
        if let base = pinnedBase {
            return UnsafeRawPointer(base.advanced(by: start))
                .loadUnaligned(as: T.self)
                .littleEndian
        }
        return data!.withUnsafeBytes { buf in
            buf.loadUnaligned(fromByteOffset: start, as: T.self).littleEndian
        }
    }

    @inline(__always)
    public func deserialize_str() throws -> String {
        let len = try deserialize_len()
        let (end, overflow) = location.addingReportingOverflow(len)
        guard len >= 0, !overflow, end <= byteCount else {
            throw DeserializationError.invalidInput(issue: "Input is too small")
        }
        let start = location
        location = end
        if len == 0 { return "" }
        let value: String?
        if let base = pinnedBase {
            let ptr = UnsafeBufferPointer(start: base.advanced(by: start), count: len)
            value = String(bytes: ptr, encoding: .utf8)
        } else {
            value = data!.withUnsafeBytes { buf in
                guard let base = buf.baseAddress else { return nil }
                let ptr = UnsafeBufferPointer(
                    start: base.assumingMemoryBound(to: UInt8.self).advanced(by: start),
                    count: len
                )
                return String(bytes: ptr, encoding: .utf8)
            }
        }
        guard let value else {
            throw DeserializationError.invalidInput(issue: "Incorrect UTF8 string")
        }
        return value
    }

    public func deserialize_bytes() throws -> [UInt8] {
        let len = try deserialize_len()
        let (end, overflow) = location.addingReportingOverflow(len)
        guard len >= 0, !overflow, end <= byteCount else {
            throw DeserializationError.invalidInput(issue: "Input is too small")
        }
        let start = location
        location = end
        if len == 0 { return [] }
        if let base = pinnedBase {
            let ptr = UnsafeBufferPointer(start: base.advanced(by: start), count: len)
            return Array(ptr)
        }
        return data!.withUnsafeBytes { buf in
            guard let base = buf.baseAddress else { return [] }
            let ptr = UnsafeBufferPointer(
                start: base.assumingMemoryBound(to: UInt8.self).advanced(by: start),
                count: len
            )
            return Array(ptr)
        }
    }

    public func deserialize_bool() throws -> Bool {
        let value = try deserialize_u8()
        switch value {
        case 0: return false
        case 1: return true
        default:
            throw DeserializationError.invalidInput(issue: "Incorrect value for boolean: \(value)")
        }
    }

    public func deserialize_unit() throws {}

    @inline(__always)
    public func deserialize_u8() throws -> UInt8 {
        try readFixed(UInt8.self)
    }

    @inline(__always)
    public func deserialize_u16() throws -> UInt16 {
        try readFixed(UInt16.self)
    }

    @inline(__always)
    public func deserialize_u32() throws -> UInt32 {
        try readFixed(UInt32.self)
    }

    @inline(__always)
    public func deserialize_u64() throws -> UInt64 {
        try readFixed(UInt64.self)
    }

    public func deserialize_u128() throws -> UInt128 {
        let low = try deserialize_u64()
        let high = try deserialize_u64()
        return UInt128(high: high, low: low)
    }

    @inline(__always)
    public func deserialize_i8() throws -> Int8 {
        Int8(bitPattern: try deserialize_u8())
    }

    @inline(__always)
    public func deserialize_i16() throws -> Int16 {
        Int16(bitPattern: try deserialize_u16())
    }

    @inline(__always)
    public func deserialize_i32() throws -> Int32 {
        Int32(bitPattern: try deserialize_u32())
    }

    @inline(__always)
    public func deserialize_i64() throws -> Int64 {
        Int64(bitPattern: try deserialize_u64())
    }

    public func deserialize_i128() throws -> Int128 {
        let low = try deserialize_u64()
        let high = try deserialize_i64()
        return Int128(high: high, low: low)
    }

    @inline(__always)
    public func deserialize_option_tag() throws -> Bool {
        let value = try deserialize_u8()
        switch value {
        case 0: return false
        case 1: return true
        default:
            throw DeserializationError.invalidInput(
                issue: "Incorrect value for option tag: \(value)")
        }
    }

    public func get_buffer_offset() -> Int {
        location
    }
}
