//! Media playback core: dynamic libmpv bindings, local streaming proxy,
//! caption normalization, aspect-ratio/letterbox cropping, Shorts preloader,
//! and pure playback state helpers.
pub mod aspect;
pub mod captions;
pub mod mpv;
pub mod playback_logic;
pub mod proxy;
pub mod shorts_preload;

