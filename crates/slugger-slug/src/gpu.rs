///! This file provides the support for the Slugger types into packed GPU compatible 
/// types
use packed_struct::prelude::*;

pub trait From<Slugger> for SluggerGPU {

}
/// packed `Slugger` type for sending the shader
pub struct SluggerGPU {}
/// packed `SluggerAtlas` type
pub struct SluggerAtlasGPU {}

