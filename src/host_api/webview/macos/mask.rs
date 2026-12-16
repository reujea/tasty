use super::*;

impl PlatformWebView {
    /// 안내 카드와 불투명 오버레이 상자를 겹치지 않는 보이는 사각형의 layer mask로 그림에서 뺀다. 안내
    /// 카드는 `hitTest:`에서도 뺀다. 같은 입력·크기면 다시 만들지 않는다. layer가 없으면 거짓이다.
    pub(super) fn apply_mask(&self) -> bool {
        let input = self.mask.borrow().clone();
        let view_bounds = self.webview.bounds();
        let key = (
            input.clone(),
            view_bounds.size.width,
            view_bounds.size.height,
        );
        if self.applied_mask.borrow().as_ref() == Some(&key) {
            return true;
        }
        let scale = if input.scale_factor > 0.0 {
            input.scale_factor
        } else {
            1.0
        };
        let flipped = self.webview.isFlipped();
        let to_points = |&[x, y, w, h]: &[i32; 4]| {
            let (x, y, w, h) = (
                f64::from(x) / scale,
                f64::from(y) / scale,
                f64::from(w) / scale,
                f64::from(h) / scale,
            );
            let origin_y = if flipped {
                y
            } else {
                view_bounds.size.height - y - h
            };
            NSRect::new(NSPoint::new(x, origin_y), NSSize::new(w, h))
        };
        *self.webview.ivars().clip_holes.borrow_mut() =
            pointer_holes(&input).map(to_points).collect();
        if drawing_holes(&input).next().is_none() {
            // SAFETY: main thread AppKit. 이 뷰의 layer를 읽기만 한다.
            let layer: Option<Retained<objc2_quartz_core::CALayer>> =
                unsafe { msg_send![&*self.webview, layer] };
            if let Some(layer) = layer {
                // SAFETY: main thread. mask를 지우면 layer 전체가 다시 보인다.
                unsafe { layer.setMask(None) };
            }
            *self.applied_mask.borrow_mut() = Some(key);
            return true;
        }
        self.webview.setWantsLayer(true);
        // SAFETY: main thread AppKit. layer-backed 뷰의 layer를 읽는다.
        let layer: Option<Retained<objc2_quartz_core::CALayer>> =
            unsafe { msg_send![&*self.webview, layer] };
        let Some(layer) = layer else {
            return false;
        };
        let holes: Vec<[i32; 4]> = drawing_holes(&input).copied().collect();
        // 뷰 크기를 물리 px 로 올림해 오른쪽·아래 끝까지 덮는다. layer 밖은 mask 와 관계없다.
        let px = |points: f64| (points * scale).ceil() as i32;
        let visible = super::super::page_mask::visible_rects(
            px(view_bounds.size.width),
            px(view_bounds.size.height),
            &holes,
        );
        let mask = objc2_quartz_core::CAShapeLayer::new();
        mask.setFrame(layer.bounds());
        let path = objc2_core_graphics::CGMutablePath::new();
        for r in &visible {
            // SAFETY: 변환 행렬은 null(항등)이다. path는 이 함수 동안 살아 있다.
            unsafe {
                objc2_core_graphics::CGMutablePath::add_rect(
                    Some(&path),
                    std::ptr::null(),
                    to_points(r),
                )
            };
        }
        let shape: &objc2_core_graphics::CGPath = &path;
        mask.setPath(Some(shape));
        // SAFETY: main thread. mask는 layer가 retain한다.
        unsafe { layer.setMask(Some(&mask)) };
        *self.applied_mask.borrow_mut() = Some(key);
        true
    }
}
