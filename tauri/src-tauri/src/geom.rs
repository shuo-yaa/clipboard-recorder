//! 窗口几何纯计算（不依赖 tauri，可单独 rustc --test 验证）

/// 解析 "宽x高+X+Y"（物理像素），如 "716x1049+220+422"、"800x600-100-50"
pub fn parse_geometry(s: &str) -> Option<(u32, u32, i32, i32)> {
    let s = s.trim();
    let xpos = s.find('x')?;
    let w: u32 = s[..xpos].parse().ok()?;
    let rest = &s[xpos + 1..];
    let off = rest.find(['+', '-'])?;
    let h: u32 = rest[..off].parse().ok()?;
    let rest2 = &rest[off..];
    let sep = rest2[1..].find(['+', '-'])? + 1;
    let gx: i32 = rest2[..sep].parse().ok()?;
    let gy: i32 = rest2[sep..].parse().ok()?;
    Some((w, h, gx, gy))
}

/// 纯计算（物理像素校验 → 逻辑像素输出）：屏物理尺寸/缩放 + 已保存 geometry 字符串 → (w,h,x,y) 逻辑像素
pub fn plan_geometry(sw: f64, sh: f64, scale: f64, saved: &str) -> (f64, f64, f64, f64) {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    // 默认尺寸：w = min(478*S, 屏宽*0.92)，h = min(700*S, 屏高*0.78)，位置 (sw-w)/2, (sh-h)/2.6
    let def_w = (478.0 * scale).round().min((sw * 0.92).round());
    let def_h = (700.0 * scale).round().min((sh * 0.78).round());
    let mut pw = def_w;
    let mut ph = def_h;
    let mut px = ((sw - def_w) / 2.0).round();
    let mut py = ((sh - def_h) / 2.6).round();

    if let Some((gw, gh, gx, gy)) = parse_geometry(saved) {
        let (fw, fh, fx, fy) = (gw as f64, gh as f64, gx as f64, gy as f64);
        if fw > 200.0
            && fw <= sw
            && fh > 200.0
            && fh <= sh
            && fx > -sw
            && fx < sw
            && fy > -sh
            && fy < sh
        {
            pw = fw;
            ph = fh;
            px = fx;
            py = fy;
        }
    }
    // 物理像素 ÷ scale → 逻辑像素交给 set_size / set_position
    (pw / scale, ph / scale, px / scale, py / scale)
}


#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9
            && (a.1 - b.1).abs() < 1e-9
            && (a.2 - b.2).abs() < 1e-9
            && (a.3 - b.3).abs() < 1e-9
    }

    #[test]
    fn parse_basic_and_negative() {
        assert_eq!(parse_geometry("716x1049+220+422"), Some((716, 1049, 220, 422)));
        assert_eq!(parse_geometry("800x600-100-50"), Some((800, 600, -100, -50)));
        assert_eq!(parse_geometry(""), None);
        assert_eq!(parse_geometry("bad"), None);
        assert_eq!(parse_geometry("716x1049+220"), None);
    }

    #[test]
    fn default_at_100_150_200() {
        // 1920x1080 100%: w=478, h=700, x=(1920-478)/2=721, y=(1080-700)/2.6=146.15->146
        assert_eq!(plan_geometry(1920.0, 1080.0, 1.0, ""), (478.0, 700.0, 721.0, 146.0));
        // 150%: w=min(717,1766)=717, h=min(1050,842)=842, x=(1920-717)/2=601.5->602, y=(1080-842)/2.6=91.54->92
        assert!(close(
            plan_geometry(1920.0, 1080.0, 1.5, ""),
            (478.0, 842.0 / 1.5, 602.0 / 1.5, 92.0 / 1.5)
        ));
        // 200%: w=min(956,1766)=956, h=min(1400,842)=842, x=(1920-956)/2=482, y=92
        assert_eq!(plan_geometry(1920.0, 1080.0, 2.0, ""), (478.0, 421.0, 241.0, 46.0));
    }

    #[test]
    fn default_on_3840x2160_at_200() {
        // 4K 200%（逻辑 1920x1080）：w=956, h=1400, x=(3840-956)/2=1442, y=(2160-1400)/2.6=292.31->292
        assert_eq!(plan_geometry(3840.0, 2160.0, 2.0, ""), (478.0, 700.0, 721.0, 146.0));
    }

    #[test]
    fn restore_saved_physical_divides_by_scale() {
        // 150% 屏保存的物理像素 716x1049+220+422 → 逻辑 ÷1.5
        let t = plan_geometry(1920.0, 1080.0, 1.5, "716x1049+220+422");
        assert!(close(t, (716.0 / 1.5, 1049.0 / 1.5, 220.0 / 1.5, 422.0 / 1.5)));
        // 200% 屏保存物理像素 800x1000+100+100 → 逻辑 400x500+(50,50)
        assert_eq!(
            plan_geometry(1920.0, 1080.0, 2.0, "800x1000+100+100"),
            (400.0, 500.0, 50.0, 50.0)
        );
    }

    #[test]
    fn restore_then_snapshot_is_stable() {
        // 恢复→逻辑→乘回 scale→拼回字符串，不得放大
        for &(scale, saved) in &[(1.0_f64, "716x1049+220+422"), (1.5, "716x1049+220+422"), (2.0, "800x1000+100+100")] {
            let (w, h, x, y) = plan_geometry(1920.0, 1080.0, scale, saved);
            let back = format!(
                "{}x{}+{}+{}",
                (w * scale).round() as i64,
                (h * scale).round() as i64,
                (x * scale).round() as i64,
                (y * scale).round() as i64
            );
            assert_eq!(back, saved, "scale={}", scale);
        }
    }

    #[test]
    fn invalid_saved_falls_back_to_default() {
        let d = plan_geometry(1920.0, 1080.0, 1.5, "");
        assert_eq!(plan_geometry(1920.0, 1080.0, 1.5, "716x2000+220+422"), d);
        assert_eq!(plan_geometry(1920.0, 1080.0, 1.5, "100x100+10+10"), d);
        assert_eq!(plan_geometry(1920.0, 1080.0, 1.5, "716x1049+5000+422"), d);
        assert_eq!(plan_geometry(1920.0, 1080.0, 1.5, "716x1049+220-2000"), d);
    }
}
