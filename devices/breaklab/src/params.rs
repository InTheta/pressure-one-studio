// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use suhina_device_api::{ParamInfo as P, Scale, Unit};
const fn amount(id: &'static str, name: &'static str, d: f64) -> P {
    P::continuous(id, name, (0., 1.), d, Unit::Percent, Scale::Linear)
}
macro_rules! parameters {
 ($($key:ident => $spec:expr,)+) => {
 #[derive(Clone, Copy)]
 pub(super) enum Key { $($key,)+ }
 pub(super) const COUNT:usize=[$(Key::$key,)+].len();
 pub static PARAMS:[P;COUNT]=[$($spec,)+];
 };
}

parameters! {
 Page=>P::choice("page","Page",&["Source","Steps","Motion","FX","Groove"],0),
 Playback=>P::choice("playback","Playback",&["Gate","One shot","Loop","Slices"],3),
 Start=>amount("start","Start",0.),
 End=>amount("end","End",1.),
 SliceBy=>P::choice("slice_by","Slice by",&["Transient","Beat","Region","Manual"],2),
 Sensitivity=>amount("sensitivity","Sensitivity",15./31.),
 Root=>P::integer("root","First pad",(0,44),36,Unit::Key),
 Sync=>P::toggle("sync","Sync",true),
 Bpm=>P::continuous("bpm","Free BPM",(40.,300.),170.,Unit::None,Scale::Linear),
 Fit=>P::toggle("fit","Fit slice",false),
 Style=>P::choice("style","Style",&["Pocket","Roller","Jungle","End fill","Vocal"],0),
 Bars=>P::choice("bars","Bars",&["1 bar","2 bars","4 bars"],0),
 Seed=>P::integer("seed","Seed",(1,65535),1,Unit::None),
 Variation=>amount("variation","Variation",0.),
 Fill=>amount("fill","Fill",0.),
 Swing=>amount("swing","Swing",0.),
 Speed=>P::continuous("speed","Speed",(0.125,4.),1.,Unit::None,Scale::Logarithmic),
 Ramp=>P::continuous("ramp","Ramp octaves",(-3.,3.),0.,Unit::Octaves,Scale::Linear),
 Pitch=>P::continuous("pitch","Pitch",(-24.,24.),0.,Unit::Semitones,Scale::Linear),
 Reverse=>P::toggle("reverse","Reverse",false),
 Stutter=>P::integer("stutter","Stutter",(1,16),1,Unit::None),
 Chop=>amount("chop","Chop",0.),
 Filter=>P::choice("filter","Filter",&["Off","Low pass","Band pass","High pass"],0),
 Cutoff=>P::continuous("cutoff","Cutoff",(30.,20000.),8000.,Unit::Hertz,Scale::Logarithmic),
 Resonance=>amount("resonance","Resonance",0.15),
 Drive=>amount("drive","Drive",0.),
 Echo=>amount("echo","Dub echo",0.),
 Feedback=>amount("feedback","Feedback",0.35),
 Width=>amount("width","Auto pan",0.),
 Gain=>P::continuous("gain","Gain",(-60.,6.),-6.,Unit::Decibels,Scale::Linear),
 Step01=>P::integer("step_01","Slice 01",(0,128),1,Unit::None),
 Step02=>P::integer("step_02","Slice 02",(0,128),2,Unit::None),
 Step03=>P::integer("step_03","Slice 03",(0,128),3,Unit::None),
 Step04=>P::integer("step_04","Slice 04",(0,128),4,Unit::None),
 Step05=>P::integer("step_05","Slice 05",(0,128),5,Unit::None),
 Step06=>P::integer("step_06","Slice 06",(0,128),6,Unit::None),
 Step07=>P::integer("step_07","Slice 07",(0,128),7,Unit::None),
 Step08=>P::integer("step_08","Slice 08",(0,128),8,Unit::None),
 Step09=>P::integer("step_09","Slice 09",(0,128),9,Unit::None),
 Step10=>P::integer("step_10","Slice 10",(0,128),10,Unit::None),
 Step11=>P::integer("step_11","Slice 11",(0,128),11,Unit::None),
 Step12=>P::integer("step_12","Slice 12",(0,128),12,Unit::None),
 Step13=>P::integer("step_13","Slice 13",(0,128),13,Unit::None),
 Step14=>P::integer("step_14","Slice 14",(0,128),14,Unit::None),
 Step15=>P::integer("step_15","Slice 15",(0,128),15,Unit::None),
 Step16=>P::integer("step_16","Slice 16",(0,128),16,Unit::None),
 Roll01=>P::integer("roll_01","Hits 01",(1,16),1,Unit::None),
 Roll02=>P::integer("roll_02","Hits 02",(1,16),1,Unit::None),
 Roll03=>P::integer("roll_03","Hits 03",(1,16),1,Unit::None),
 Roll04=>P::integer("roll_04","Hits 04",(1,16),1,Unit::None),
 Roll05=>P::integer("roll_05","Hits 05",(1,16),1,Unit::None),
 Roll06=>P::integer("roll_06","Hits 06",(1,16),1,Unit::None),
 Roll07=>P::integer("roll_07","Hits 07",(1,16),1,Unit::None),
 Roll08=>P::integer("roll_08","Hits 08",(1,16),1,Unit::None),
 Roll09=>P::integer("roll_09","Hits 09",(1,16),1,Unit::None),
 Roll10=>P::integer("roll_10","Hits 10",(1,16),1,Unit::None),
 Roll11=>P::integer("roll_11","Hits 11",(1,16),1,Unit::None),
 Roll12=>P::integer("roll_12","Hits 12",(1,16),1,Unit::None),
 Roll13=>P::integer("roll_13","Hits 13",(1,16),1,Unit::None),
 Roll14=>P::integer("roll_14","Hits 14",(1,16),1,Unit::None),
 Roll15=>P::integer("roll_15","Hits 15",(1,16),1,Unit::None),
 Roll16=>P::integer("roll_16","Hits 16",(1,16),1,Unit::None),
 Grid=>P::choice("grid","Grid",&["1/16","1/16 triplet"],0),
 Meter=>P::choice("meter","Pattern meter",&["4/4","7/8","5/8"],0),
 Kick=>P::integer("kick","Kick slice",(0,128),0,Unit::None),
 Snare=>P::integer("snare","Snare slice",(0,128),0,Unit::None),
 StrikePitch=>P::integer("strike_pitch","Pitch per hit",(-12,12),0,Unit::Semitones),
}
