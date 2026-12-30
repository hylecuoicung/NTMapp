//! Premiere Pro projects through `file.import`: the user's path from the document on disk to a
//! saved FilmCraft project that opens again, with the media the project names linked.

use filmcraft_media::DemoScene;
use filmcraft_project::ItemId;
use filmcraft_time::{TICKS_PER_SECOND, Tick};
use serde_json::json;

use crate::Session;
use crate::media_test_util::{make_movie, tmp_dir};

/// Premiere's orange marker colour, stored as `0xAABBGGRR`.
const MARKER_RGB: [u8; 3] = [0xe9, 0x6f, 0x24];

/// One sequence with a linked video and audio clip of `media` (3 s to 5 s, from 1 s into the
/// media) and an orange marker at 2 s, in Premiere's uncompressed project XML. The same document
/// as craft-prproj's `linked_av_xml` mapping test (storytold/craft-libs#6573) with its media path a
/// parameter, plus a marker record in the shape of craft-prproj's `marker_fixture`.
pub(crate) fn linked_av_project(media: &str) -> String {
    let t = TICKS_PER_SECOND;
    let (start, end) = (3 * t, 5 * t);
    let [r, g, b] = MARKER_RGB.map(u32::from);
    let color = 0xff00_0000 | b << 16 | g << 8 | r;
    let marker = format!(r#"{{"DVAMarker":{{"mCuePointList":[{{"mKey":"k","mValue":"{{\"color\":{color}}}"}}],"mName":"note","mStartTime":{{"ticks":{two}}},"mType":"Comment"}}}}"#, two = 2 * t)
        .replace('"', "&quot;");
    format!(
        r#"<PremiereData>
<Sequence ObjectUID="s"><MarkerOwner><Markers ObjectRef="sm"/></MarkerOwner><Name>Example</Name><TrackGroups><TrackGroup><Second ObjectRef="vg"/></TrackGroup><TrackGroup><Second ObjectRef="ag"/></TrackGroup></TrackGroups></Sequence>
<VideoTrackGroup ObjectID="vg"><TrackGroup><FrameRate>10584000000</FrameRate><Tracks><Track ObjectURef="vt"/></Tracks></TrackGroup></VideoTrackGroup>
<AudioTrackGroup ObjectID="ag"><TrackGroup><FrameRate>5292000</FrameRate><Tracks><Track ObjectURef="at"/></Tracks></TrackGroup></AudioTrackGroup>
<VideoClipTrack ObjectUID="vt"><ClipTrack><Track><Index>0</Index></Track><ClipItems><TrackItems><TrackItem ObjectRef="v"/></TrackItems></ClipItems></ClipTrack></VideoClipTrack>
<AudioClipTrack ObjectUID="at"><ClipTrack><Track><Index>0</Index></Track><ClipItems><TrackItems><TrackItem ObjectRef="a"/></TrackItems></ClipItems></ClipTrack></AudioClipTrack>
<VideoClipTrackItem ObjectID="v"><ClipTrackItem><TrackItem><Start>{start}</Start><End>{end}</End></TrackItem><SubClip ObjectRef="sv"/></ClipTrackItem></VideoClipTrackItem>
<AudioClipTrackItem ObjectID="a"><ClipTrackItem><TrackItem><Start>{start}</Start><End>{end}</End></TrackItem><SubClip ObjectRef="sa"/></ClipTrackItem></AudioClipTrackItem>
<SubClip ObjectID="sv"><Name>example.mov</Name><Clip ObjectRef="vc"/></SubClip><SubClip ObjectID="sa"><Name>example.mov</Name><Clip ObjectRef="ac"/></SubClip>
<VideoClip ObjectID="vc"><InPoint>{t}</InPoint><OutPoint>{start}</OutPoint><PlaybackSpeed>1</PlaybackSpeed></VideoClip>
<AudioClip ObjectID="ac"><InPoint>{t}</InPoint><OutPoint>{start}</OutPoint><PlaybackSpeed>1</PlaybackSpeed></AudioClip>
<Media><Title>example.mov</Title><FilePath>{media}</FilePath></Media>
<Markers ObjectID="sm"><Markers><Marker Index="0"><Second ObjectRef="m"/></Marker></Markers></Markers>
<Marker ObjectID="m"><DVAMarker>{marker}</DVAMarker></Marker>
<Link ObjectID="link"><TrackItemGroup><TrackItems><TrackItem ObjectRef="v"/><TrackItem ObjectRef="a"/></TrackItems></TrackItemGroup></Link>
</PremiereData>"#
    )
}

#[test]
fn a_premiere_project_imports_with_its_media_linked_and_the_saved_project_opens_again() {
    let d = tmp_dir("prproj-import");
    let movie = d.join("example.mov");
    make_movie(&movie, DemoScene::OceanSunset, 64, 36, 96);
    let doc = d.join("edit.prproj");
    std::fs::write(&doc, linked_av_project(&movie.to_string_lossy())).unwrap();
    let mut s = Session::default();
    let r = s.execute("file.import", json!({"paths": [doc.to_string_lossy()]})).unwrap();
    assert_eq!(r["errors"].as_array().map(Vec::len), Some(0), "{r}");
    let report = &r["documents"][0];
    assert_eq!((report["linkedMedia"].as_u64(), report["offlineMedia"].as_array().map(Vec::len)), (Some(1), Some(0)), "{report}");
    let seq = ItemId(r["sequences"][0].as_u64().unwrap_or_else(|| panic!("no sequence in {r}")));
    let q = s.project.sequence(seq).unwrap();
    let (v, a) = (&q.video_tracks[0].items[0], &q.audio_tracks[0].items[0]);
    assert!(v.link.is_some() && v.link == a.link, "Premiere's link group stays one");
    assert_eq!(v.item, a.item, "one media item for both");
    assert_eq!((a.start, a.duration, a.source_in), (Tick(3 * TICKS_PER_SECOND), Tick(2 * TICKS_PER_SECOND), Tick(TICKS_PER_SECOND)));
    assert_eq!(q.markers.iter().map(|m| m.rgb()).collect::<Vec<_>>(), [MARKER_RGB], "the marker keeps Premiere's colour");
    // the saved file opens again and holds the same project
    let path = d.join("p.fcproj").to_string_lossy().to_string();
    s.execute("file.saveAs", json!({"path": path})).unwrap();
    let mut t = Session::default();
    t.execute("file.open", json!({"path": path})).unwrap();
    assert_eq!(filmcraft_format::encode(&t.project, false), filmcraft_format::encode(&s.project, false));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn what_a_premiere_import_could_not_read_is_in_its_report() {
    let d = tmp_dir("prproj-report");
    let doc = d.join("edit.prproj");
    let xml = linked_av_project("/nowhere/example.mov").replace("<FrameRate>10584000000</FrameRate>", "");
    std::fs::write(&doc, xml).unwrap();
    let mut s = Session::default();
    let r = s.execute("file.import", json!({"paths": [doc.to_string_lossy()]})).unwrap();
    let notes = r["documents"][0]["report"].as_array().unwrap();
    assert!(notes.iter().any(|n| n.as_str().is_some_and(|n| n.contains("frame rate"))), "{r}");
    assert_eq!(r["documents"][0]["offlineMedia"].as_array().map(Vec::len), Some(1), "{r}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_damaged_premiere_project_is_reported_not_skipped() {
    let d = tmp_dir("prproj-damaged");
    let doc = d.join("edit.prproj");
    std::fs::write(&doc, [0x1f, 0x8b, 8, 0, 0, 0]).unwrap();
    let mut s = Session::default();
    let before = s.project.items.len();
    let r = s.execute("file.import", json!({"paths": [doc.to_string_lossy()]}));
    let errors = r.as_ref().map_or(1, |v| v["errors"].as_array().map_or(0, Vec::len));
    assert!(errors > 0, "the user is told: {r:?}");
    assert_eq!(s.project.items.len(), before, "nothing half-imported");
    let _ = std::fs::remove_dir_all(&d);
}

/// NTMapp: [`linked_av_project`] with `video` as the picture clip's component chain and `sound` as the
/// sound clip's. `extra` is what else goes into the picture clip's track item.
fn project_with_effects(video: &[String], sound: &[String], extra: &str) -> String {
    let chain = |id: &str, prefix: &str, components: &[String]| {
        let refs: String = (0..components.len()).map(|i| format!(r#"<Component Index="{i}" ObjectRef="{prefix}{i}"/>"#)).collect();
        format!(r#"<VideoComponentChain ObjectID="{id}"><ComponentChain><Components>{refs}</Components></ComponentChain></VideoComponentChain>"#)
    };
    let owner = |id: &str| format!(r#"<ComponentOwner><Components ObjectRef="{id}"/></ComponentOwner>"#);
    linked_av_project("/nowhere/example.mov")
        .replace(r#"<SubClip ObjectRef="sv"/></ClipTrackItem>"#, &format!(r#"{}<SubClip ObjectRef="sv"/></ClipTrackItem>{extra}"#, owner("vch")))
        .replace(r#"<SubClip ObjectRef="sa"/></ClipTrackItem>"#, &format!(r#"{}<SubClip ObjectRef="sa"/></ClipTrackItem>"#, owner("ach")))
        .replace("</PremiereData>", &format!("{}{}{}{}</PremiereData>", chain("vch", "vc-", video), chain("ach", "ac-", sound), video.concat(), sound.concat()))
}

/// A component of a chain ([`project_with_effects`]) with its controls: id, name and the rest of the control's XML.
fn component(id: &str, match_name: &str, display: &str, controls: &[(i32, &str, String)], more: &str) -> String {
    let refs: String = (0..controls.len()).map(|i| format!(r#"<Param Index="{i}" ObjectRef="{id}p{i}"/>"#)).collect();
    let params: String = controls
        .iter()
        .enumerate()
        .map(|(i, (number, name, value))| {
            format!(r#"<VideoComponentParam ObjectID="{id}p{i}"><Name>{name}</Name><ParameterID>{number}</ParameterID>{value}</VideoComponentParam>"#)
        })
        .collect();
    format!(
        r#"<VideoFilterComponent ObjectID="{id}"><Component><Params>{refs}</Params><DisplayName>{display}</DisplayName></Component>{more}<MatchName>{match_name}</MatchName></VideoFilterComponent>{params}"#
    )
}

/// A control's value that does not change.
fn still(value: &str) -> String {
    format!("<StartKeyframe>-91445760000000000,{value},0,0,0,0,0,0</StartKeyframe>")
}

/// The import of `xml`: the picture clip, the sound clip and the report.
fn imported_clips(name: &str, xml: &str) -> (filmcraft_project::TrackItem, filmcraft_project::TrackItem, String) {
    let d = tmp_dir(name);
    let doc = d.join("edit.prproj");
    std::fs::write(&doc, xml).unwrap();
    let mut s = Session::default();
    let r = s.execute("file.import", json!({"paths": [doc.to_string_lossy()]})).unwrap();
    let _ = std::fs::remove_dir_all(&d);
    assert_eq!(r["errors"].as_array().map(Vec::len), Some(0), "{r}");
    let q = s.project.sequence(ItemId(r["sequences"][0].as_u64().unwrap())).unwrap();
    (q.video_tracks[0].items[0].clone(), q.audio_tracks[0].items[0].clone(), r["documents"][0]["report"].to_string())
}

const FRAME: &str = "<FrameRect>0,0,1000,500</FrameRect>";

/// The report on the same project without any effects: what an import that loses nothing says.
fn plain_report() -> String {
    imported_clips("prproj-plain", &project_with_effects(&[], &[], FRAME)).2
}

#[test]
fn a_clips_effects_come_with_their_settings_in_their_order() {
    let t = TICKS_PER_SECOND;
    let blur = format!("{}<Keyframes>{t},0.,0,0,0,0.1,20,0.1;{},40.,4,0,20,0.1,0,0.3;</Keyframes>", still("0."), 3 * t);
    let video = [
        // the project was saved in another language: the match name counts
        component("vc-0", "AE.ADBE Gaussian Blur 2", "Weichzeichner", &[(1, "Stärke", blur)], ""),
        component("vc-1", "AE.ADBE Mirror", "Mirror", &[(1, "Reflection Center", still("0.25:0.5"))], ""),
        component("vc-2", "AE.ADBE AECrop", "Crop", &[(1, "Left", still("30."))], "<Bypass>true</Bypass>"),
        component("vc-3", "AE.ACME Sparkle", "Sparkle", &[(1, "Amount", still("5."))], ""),
    ];
    let (v, _, report) = imported_clips("prproj-effects", &project_with_effects(&video, &[], FRAME));
    let own: Vec<_> = v.effects.iter().filter(|e| e.def().is_some_and(|d| !d.intrinsic)).collect();
    assert_eq!(own.iter().map(|e| e.effect.as_str()).collect::<Vec<_>>(), ["gaussian_blur", "mirror", "crop"]);
    let blurriness = &own[0].params["blurriness"];
    assert_eq!(blurriness.keyframes.iter().map(|k| k.time).collect::<Vec<_>>(), [Tick(t), Tick(3 * t)], "in the media's time");
    assert!(blurriness.f64_at(Tick(2 * t)) > 5.0 && blurriness.f64_at(Tick(2 * t)) < 35.0, "it changes between them");
    assert_eq!(own[1].vec2_at("center", Tick::ZERO), filmcraft_geom::Vec2::new(250.0, 250.0), "a point in the clip's own picture");
    assert!(own[0].enabled && !own[2].enabled, "an effect that is switched off stays so");
    assert!(report.contains("Sparkle") && !report.contains("Weichzeichner"), "only what is missing is named: {report}");
}

#[test]
fn a_clips_motion_opacity_and_scale_to_frame_size_come_with_it() {
    let video = [
        component(
            "vc-0",
            "AE.ADBE Motion",
            "Bewegung",
            &[
                (1, "Position", still("0.25:0.75")),
                (2, "Skalierung", still("50.")),
                (3, "Breite", still("80.")),
                (4, " ", still("false")),
                (6, "Ankerpunkt", still("0.1:0.2")),
                (8, "Links", still("10.")),
            ],
            "",
        ),
        // 22 is Screen
        component("vc-1", "AE.ADBE Opacity", "Deckkraft", &[(1, "Deckkraft", still("40.")), (2, "Modus", still("22")), (3, "Modus", still("10"))], ""),
    ];
    let xml = project_with_effects(&video, &[], FRAME)
        .replace("<PlaybackSpeed>1</PlaybackSpeed></VideoClip>", "<ScaleToFramePolicy>1</ScaleToFramePolicy></VideoClip>");
    let (v, a, report) = imported_clips("prproj-motion", &xml);
    let (motion, opacity) = (v.effect("motion").unwrap(), v.effect("opacity").unwrap());
    let position = motion.vec2_at("position", Tick::ZERO);
    assert!(position.x > 0.0 && position.x < position.y, "a quarter across and three quarters down the frame: {position:?}");
    assert_eq!(motion.vec2_at("anchor", Tick::ZERO), filmcraft_geom::Vec2::new(100.0, 100.0), "in the clip's own picture");
    assert_eq!((motion.f64_at("scale", Tick::ZERO), motion.f64_at("scale_width", Tick::ZERO)), (50.0, 80.0));
    assert_eq!(motion.params["uniform_scale"].value.as_bool(), Some(false));
    assert_eq!(v.effects.last().map(|e| (e.effect.as_str(), e.f64_at("left", Tick::ZERO))), Some(("crop", 10.0)), "Motion's crop comes last");
    let blend = opacity.f64_at("blend", Tick::ZERO) as usize;
    assert_eq!((opacity.f64_at("opacity", Tick::ZERO), filmcraft_project::effect::BLEND_MODES[blend]), (40.0, "Screen"));
    assert!(v.scale_to_frame && !a.scale_to_frame, "the picture was fitted to the frame");
    assert_eq!(report, plain_report(), "nothing was lost");
}

#[test]
fn a_keyframe_eases_only_where_the_project_has_it_at_rest() {
    let t = TICKS_PER_SECOND;
    // from 0 to 40 at one speed though the keyframes are Bezier ones, then slowing down at both ends, then held
    let keys = format!("0,0.,5,0,0,0.1,20,0.1;{},40.,5,0,20,0.1,0,0.3;{},0.,5,0,0,0.3,0,0.3;{},40.,4,0,0,0,0,0;{},0.,4,0,0,0,0,0;", 2 * t, 4 * t, 6 * t, 8 * t);
    let blur = component("vc-0", "AE.ADBE Gaussian Blur 2", "Blur", &[(1, "Blurriness", format!("{}<Keyframes>{keys}</Keyframes>", still("0.")))], "");
    let (v, _, _) = imported_clips("prproj-keyframes", &project_with_effects(&[blur], &[], FRAME));
    let at = |halves: i64| v.effect("gaussian_blur").unwrap().f64_at("blurriness", Tick(halves * t / 2));
    assert!((at(1) - 10.0).abs() < 1.0 && (at(3) - 30.0).abs() < 1.0, "a straight line: {} {}", at(1), at(3));
    assert!(at(5) > 31.0 && at(7) < 9.0, "slow at both ends: {} {}", at(5), at(7));
    assert!(at(12) > 39.0 && at(15) == at(12), "held until the next keyframe: {} {}", at(12), at(15));
}

#[test]
fn a_transition_is_known_in_a_project_of_another_language() {
    let xml = project_with_effects(&[], &[], FRAME).replace(r#"<SubClip ObjectRef="sv"/>"#, r#"<HeadTransition ObjectRef="ht"/><SubClip ObjectRef="sv"/>"#);
    let (start, end) = (3 * TICKS_PER_SECOND, 4 * TICKS_PER_SECOND);
    let transition = format!(
        r#"<VideoTransitionTrackItem ObjectID="ht"><TrackItem><Start>{start}</Start><End>{end}</End></TrackItem><DisplayName>Schwarzblende</DisplayName><MatchName>AE.AE_Impact_Dip_To_Black</MatchName></VideoTransitionTrackItem></PremiereData>"#
    );
    let d = tmp_dir("prproj-transition");
    let doc = d.join("edit.prproj");
    std::fs::write(&doc, xml.replace("</PremiereData>", &transition)).unwrap();
    let mut s = Session::default();
    let r = s.execute("file.import", json!({"paths": [doc.to_string_lossy()]})).unwrap();
    let _ = std::fs::remove_dir_all(&d);
    let q = s.project.sequence(ItemId(r["sequences"][0].as_u64().unwrap())).unwrap();
    let used: Vec<_> = q.video_tracks[0].transitions.iter().map(|t| t.effect.effect.as_str()).collect();
    assert_eq!(used, ["dip_to_black"], "{r}");
}

#[test]
fn an_effect_with_the_name_of_a_transition_comes_as_the_effect() {
    let wipe = |id: &str, name: &str, control: &str| component(id, &format!("AE.ADBE {name}"), name, &[(1, control, still("30."))], "");
    let video =
        [wipe("vc-0", "Radial Wipe", "Transition Completion"), wipe("vc-1", "Venetian Blinds", "Transition Completion"), wipe("vc-2", "Solarize", "Threshold")];
    let (v, _, report) = imported_clips("prproj-names", &project_with_effects(&video, &[], FRAME));
    let own: Vec<_> = v.effects.iter().filter_map(|e| e.def()).filter(|d| !d.intrinsic).map(|d| (d.name, d.kind)).collect();
    let video = filmcraft_project::EffectKind::Video;
    assert_eq!(own, [("Radial Wipe", video), ("Venetian Blinds", video), ("Solarize", video)]);
    assert_eq!(v.effect("radial_wipe_effect").unwrap().f64_at("completion", Tick::ZERO), 30.0);
    assert_eq!(report, plain_report(), "nothing was lost");
}

/// A mask component as py-premiere's `76_two_masks.prproj` (MIT) has it, with a triangle whose corners
/// are at (0.1, 0.8), (0.2, 0.1) and (0.8, 0.8) of the picture.
fn mask(id: &str, version: u32) -> String {
    let mut path: Vec<u8> = [version, 1, 0x5d56].iter().flat_map(|v| v.to_le_bytes()).collect();
    path.push(0);
    path.extend([2u32, 3].iter().flat_map(|v| v.to_le_bytes()));
    for (x, y) in [(0.1f32, 0.8f32), (0.2, 0.1), (0.8, 0.8)] {
        path.extend(0u32.to_le_bytes());
        path.extend([x, y, x, y, x, y].iter().flat_map(|v| v.to_le_bytes()));
    }
    path.push(1);
    let shape = format!(r#"<StartKeyframeValue Encoding="base64">{}</StartKeyframeValue>"#, filmcraft_project::gtemplate::base64_encode(&path));
    // moved a tenth of the picture to the right
    let controls =
        [(7, "Path", shape), (9, "Position", still("0.5:0.5")), (10, "Anchor Point", still("0.4:0.5")), (14, "Feather", still("25.")), (17, "", still("true"))];
    component(id, "AE.ADBE AEMask2", "Mask2", &controls, "")
}

#[test]
fn an_effects_mask_covers_the_same_part_of_the_picture() {
    let subs = r#"<SubComponents><SubComponent Index="0" ObjectRef="mask"/></SubComponents>"#;
    let blurred = |mask: String| {
        let mosaic = component("vc-0", "AE.ADBE Mosaic", "Mosaic", &[(1, "Horizontal Blocks", still("30"))], subs);
        imported_clips("prproj-mask", &project_with_effects(&[mosaic + &mask], &[], FRAME))
    };
    let (v, _, report) = blurred(mask("mask", 2));
    let effect = v.effect("mosaic").unwrap();
    let [m] = effect.masks.as_slice() else { panic!("one mask, not {}", effect.masks.len()) };
    let (min, max) = m.path_at(Tick::ZERO).bounds();
    let near = |a: f64, b: f64| (a - b).abs() < 0.01;
    assert!(near(min.x, 200.0) && near(max.x, 900.0) && near(min.y, 50.0) && near(max.y, 400.0), "{min:?} to {max:?}");
    assert!(effect.enabled && m.inverted && m.feather.f64_at(Tick::ZERO) > 0.0);
    assert_eq!(report, plain_report(), "nothing was lost");
    // a mask of a kind we cannot read must not let the effect loose on the whole picture
    let (v, _, report) = blurred(mask("mask", 9));
    let effect = v.effect("mosaic").unwrap();
    assert!(!effect.enabled && effect.masks.is_empty() && report.contains("switched off"), "{report}");
}

#[test]
fn a_masked_grade_keeps_its_mask_and_place_when_the_source_clip_is_graded_too() {
    let subs = r#"<SubComponents><SubComponent Index="0" ObjectRef="mask"/></SubComponents>"#;
    let grade = |id: &str, saturation: &str, more: &str| component(id, "AE.ADBE Lumetri", "Lumetri Color", &[(20, "Saturation", still(saturation))], more);
    let blur = component("vc-0", "AE.ADBE Gaussian Blur 2", "Gaussian Blur", &[(1, "Blurriness", still("10."))], "");
    let source = format!(
        r#"<MasterClip ObjectUID="mc"><VideoComponentChains><VideoComponentChain Index="0" ObjectRef="mch"/></VideoComponentChains></MasterClip><VideoComponentChain ObjectID="mch"><ComponentChain><Components><Component Index="0" ObjectRef="mg"/></Components></ComponentChain></VideoComponentChain>{}</PremiereData>"#,
        grade("mg", "150.", "")
    );
    let xml = project_with_effects(&[blur, grade("vc-1", "0.", subs) + &mask("mask", 2)], &[], FRAME)
        .replace(r#"<Clip ObjectRef="vc"/>"#, r#"<Clip ObjectRef="vc"/><MasterClip ObjectURef="mc"/>"#)
        .replace("</PremiereData>", &source);
    let (v, _, report) = imported_clips("prproj-grades", &xml);
    let own: Vec<_> = v.effects.iter().filter(|e| e.def().is_some_and(|d| !d.intrinsic)).map(|e| (e.effect.as_str(), e.masks.len())).collect();
    assert_eq!(own, [("gaussian_blur", 0), ("lumetri", 1)], "{report}");
    assert!(report.contains("Lumetri"), "the source clip's own grade is named as missing: {report}");
}

#[test]
fn what_an_effect_loses_on_the_way_is_said() {
    let t = TICKS_PER_SECOND;
    let keyed = |from: &str, to: &str| format!("{}<Keyframes>0,{from},4,0,0,0,0,0;{t},{to},4,0,0,0,0,0;</Keyframes>", still(from));
    let video = [
        component("vc-0", "AE.ADBE Opacity", "Opacity", &[(2, "Blend Mode", keyed("18", "22"))], ""),
        component("vc-1", "AE.ADBE Invert", "Invert", &[(1, "Channel", keyed("0", "3"))], ""),
        component("vc-2", "AE.ADBE Track Matte Key", "Track Matte Key", &[(1, "Matte", still("2"))], ""),
    ];
    let xml =
        project_with_effects(&video, &[], FRAME).replace("<PlaybackSpeed>1</PlaybackSpeed></VideoClip>", "<PlayBackwards>true</PlayBackwards></VideoClip>");
    let (v, _, report) = imported_clips("prproj-losses", &xml);
    assert!(report.contains("blend mode that changes") && report.contains("Channel"), "changes that cannot be kept: {report}");
    let matte = v.effect("track_matte").unwrap();
    assert!(matte.def().unwrap().params.iter().all(|p| matte.params[p.id].value == p.default), "no track is better than a wrong one");
    assert!(report.contains("choose its track") && report.contains("backwards"), "{report}");
}

#[test]
fn a_small_file_cannot_make_a_huge_project() {
    let keys: String = (0..40_000).map(|i| format!("{},1.,0,0,0,0,0,0;", i * 1000)).collect();
    let blur = component("vc-0", "AE.ADBE Gaussian Blur 2", "Blur", &[(1, "Blurriness", format!("{}<Keyframes>{keys}</Keyframes>", still("0.")))], "");
    let again = r#"<Component ObjectRef="vc-0"/>"#.repeat(500);
    let xml = project_with_effects(&[blur], &[], FRAME).replace(r#"<Component Index="0" ObjectRef="vc-0"/>"#, &again);
    let (v, _, report) = imported_clips("prproj-huge", &xml);
    let carried = v.effects.iter().filter(|e| e.effect == "gaussian_blur").count();
    assert!(carried > 0 && carried < 500 && report.contains("more effects than can be carried"), "{carried}: {report}");
}

#[test]
fn a_sound_effect_takes_only_the_settings_whose_unit_is_known() {
    let gain = "<UpperBound>5.6234130859375</UpperBound><UnitsString>dB</UnitsString>";
    let sound = component("ac-0", "Internal Bass Stereo", "Bass", &[(1, "Boost", format!("{}{gain}", still("2."))), (2, "Bypass", still("false"))], "")
        .replace("VideoComponentParam", "AudioComponentParam");
    let unknown = component("ac-0", "Internal Bass Stereo", "Bass", &[(1, "Boost", still("0.7"))], "").replace("VideoComponentParam", "AudioComponentParam");
    let boost = |a: &filmcraft_project::TrackItem| a.effect("bass").unwrap().f64_at("boost", Tick::ZERO);
    let (_, a, _) = imported_clips("prproj-sound", &project_with_effects(&[], &[sound], ""));
    assert!((boost(&a) - 6.02).abs() < 0.01, "a gain of 2 is 6 dB, not {}", boost(&a));
    let (_, a, report) = imported_clips("prproj-sound", &project_with_effects(&[], &[unknown], ""));
    assert_eq!(boost(&a), filmcraft_project::find_effect("bass").unwrap().instance().f64_at("boost", Tick::ZERO));
    assert!(report.contains("Boost"), "{report}");
}

#[test]
fn a_damaged_effect_is_no_harm_to_the_import() {
    let subs = r#"<SubComponents><SubComponent ObjectRef="nowhere"/><SubComponent ObjectRef="vc-0"/></SubComponents>"#;
    let values = ["", "NaN", "inf:-inf", "1e999", "0.5:", ",,,,", "-91445760000000000", "18446744073709551616"];
    for value in values {
        let keys = format!("{}<Keyframes>;;x,1;{},{value},5,0,x,-1,NaN,9;9223372036854775807,{value},4;</Keyframes>", still(value), i64::MIN);
        let controls: Vec<(i32, &str, String)> = (-1..12).map(|id| (id, "Amount", keys.clone())).collect();
        let video: Vec<String> = ["Motion", "Opacity", "Mirror", "Tint", "Gaussian Blur 2", "AEMask2"]
            .iter()
            .enumerate()
            .map(|(i, name)| component(&format!("vc-{i}"), &format!("AE.ADBE {name}"), name, &controls, subs))
            .collect();
        let (v, _, _) = imported_clips("prproj-hostile", &project_with_effects(&video, &[], "<FrameRect>0,0,-1,x</FrameRect>"));
        assert!(v.effect("mirror").is_some(), "{value}");
    }
}
