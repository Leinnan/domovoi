import App

extension ModelOption {
    /// The model service whose section this model belongs to; empty for the
    /// provider's own models. The core accepts the built-in service's
    /// `native` spelling too and normalizes it when it receives the event.
    var sectionServiceId: String { modelServiceId ?? "" }
}
