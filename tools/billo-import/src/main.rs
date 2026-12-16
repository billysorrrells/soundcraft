//! Local project intelligence -> explicit empty-track reconstruction.
//! Never claims original clips, plugin state, routing or note timings were recovered.
use bravoh_daw::ParsedIntelligence;
use serde_json::json;
use std::{env, error::Error, path::Path};

fn track_script(info: &ParsedIntelligence) -> String {
    let mut out = String::from("# Billo Rust One: empty tracks ONLY, not a migrated arrangement.\n# Media, notes, routing, automation and plugin settings are not reconstructed.\n");
    for (i,t) in info.tracks.iter().enumerate() {
        let kind = match t.track_type.to_ascii_lowercase().as_str() {
            "midi" | "instrument" => "instrument",
            "audio" => "audio",
            // Unverified bus topology: do not guess a signal route.
            _ => continue,
        };
        let cleaned: String=t.name.chars().filter(|c| !c.is_control()).take(48).collect();
        let name=if cleaned.trim().is_empty(){format!("Imported track {}",i+1)}else{cleaned};
        let p=json!({"kind":kind,"format":"stereo","name":name});
        out.push_str(&format!("track.new {}\n",p));
    }
    out
}

fn run() -> Result<(), Box<dyn Error>> {
    let args:Vec<_>=env::args_os().skip(1).collect();
    if args.len()!=2 {return Err("usage: billo-import <inspect|track-script> <local project>".into());}
    let mode=args[0].to_str().ok_or("invalid mode")?;
    if mode!="inspect" && mode!="track-script" {return Err("unknown mode".into());}
    let p=Path::new(&args[1]);
    let m=std::fs::metadata(p)?;
    if m.is_file() && m.len()>64*1024*1024{return Err("project exceeds 64 MiB input limit".into());}
    let info=bravoh_daw::parse(p)?;
    if mode=="inspect" {
        println!("{}",serde_json::to_string_pretty(&json!({"schema":"billo.import.report.v1","mode":"metadata_only","lossless":false,"source":info,"warnings":["No playable arrangement reconstructed","No plugin state or routing reconstructed","Logic fields may be heuristics; missing values remain missing"]}))?);
    } else {print!("{}",track_script(&info));}
    Ok(())
}
fn main(){if let Err(e)=run(){eprintln!("Billo Import: {e}");std::process::exit(1);}}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn script_escapes_names_and_skips_unknown_routing(){
        let info:ParsedIntelligence=serde_json::from_value(json!({"daw":"logic","tracks":[{"name":"Lead\ntrack.delete {}","type":"audio","plugins":[]},{"name":"Return","type":"return","plugins":[]}],"plugins":[],"samples":[],"midi_tracks":[],"markers":[],"mixer":{"total_tracks":2,"audio_tracks":1,"midi_tracks":0,"return_tracks":1,"group_tracks":0,"has_sidechain":false},"automated_params":[]})).unwrap();
        let s=track_script(&info);
        let cmds:Vec<_>=s.lines().filter(|x|!x.starts_with('#')).collect();
        assert_eq!(cmds.len(),1);
        assert!(cmds[0].starts_with("track.new "));
        assert!(serde_json::from_str::<serde_json::Value>(cmds[0].strip_prefix("track.new ").unwrap()).is_ok());
    }
}
