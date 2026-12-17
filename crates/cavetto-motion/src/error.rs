//! Typed errors returned by the public motion engine APIs.

use thiserror::Error;

/// Recoverable failures from value conversion, interpolation, keyframe sampling,
/// path topology validation, and domain track/session control.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MotionError {
    /// The renderer or platform does not support the requested track capability.
    #[error("{reason}")]
    UnsupportedCapability {
        /// Human-readable capability failure reason supplied by negotiation.
        reason: String,
    },
    /// A control operation referenced a track id that is not present.
    #[error("unknown track_id '{track_id}'")]
    UnknownTrack {
        /// Missing track identifier.
        track_id: String,
    },
    /// SnapshotProxy transitions are not supported by the current Zed rasterizer.
    #[error("Zed v1.30.2 cannot rasterize SnapshotProxy")]
    SnapshotProxyUnsupported,
    /// Keyframe sampling requires at least one stop.
    #[error("keyframes track must have at least 1 stop")]
    EmptyKeyframes,
    /// The value family only supports structured interpolation, not scalar conversion.
    #[error("MotionValue::{kind} uses structured interpolation rather than scalar vector")]
    StructuredValue {
        /// MotionValue kind name.
        kind: &'static str,
    },
    /// A scalar slice length does not match the expected arity for the value family.
    #[error("scalar slice length {actual} incompatible with MotionValue::{kind}")]
    ScalarCount {
        /// MotionValue kind name.
        kind: &'static str,
        /// Scalar count provided by the caller.
        actual: usize,
    },
    /// Two values belong to different MotionValue families.
    #[error("incompatible MotionValue types: {from} vs {to}")]
    IncompatibleValues {
        /// Source value kind name.
        from: &'static str,
        /// Target value kind name.
        to: &'static str,
    },
    /// BoxShadow inset and outset shadows cannot be interpolated.
    #[error("cannot interpolate between inset and outset BoxShadow")]
    IncompatibleShadowInset,
    /// Two linear gradients have different stop counts.
    #[error("LinearGradient stop count mismatch: {from} vs {to}")]
    GradientStopCount {
        /// Stop count of the first gradient.
        from: usize,
        /// Stop count of the second gradient.
        to: usize,
    },
    /// Additive composition requires matching scalar dimensions.
    #[error("dimension mismatch in additive composition")]
    DimensionMismatch,
    /// Two PathOps tracks have different segment counts.
    #[error("incompatible PathOps topology: {from} vs {to} segments")]
    PathSegmentCount {
        /// Segment count of the first path.
        from: usize,
        /// Segment count of the second path.
        to: usize,
    },
    /// Path segments at the same index have different kinds.
    #[error("PathSegment mismatch at index {index}")]
    PathSegmentKind {
        /// Zero-based segment index.
        index: usize,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solver::sample_keyframes;
    use crate::value::{validate_path_topology, PathSegment};

    #[test]
    fn errors_keep_readable_messages_and_classification() {
        assert_eq!(
            MotionError::UnknownTrack {
                track_id: "x".into()
            }
            .to_string(),
            "unknown track_id 'x'"
        );
        assert_eq!(
            sample_keyframes(&[], 0.5).unwrap_err(),
            MotionError::EmptyKeyframes
        );
        assert_eq!(
            validate_path_topology(&[PathSegment::Close], &[]).unwrap_err(),
            MotionError::PathSegmentCount { from: 1, to: 0 }
        );
    }
}
