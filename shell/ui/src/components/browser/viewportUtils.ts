export const VIEWPORT_WIDTH = 1280;
export const VIEWPORT_HEIGHT = 800;

/** Maps client pointer coordinates inside the rendered stream rect to 1280x800 CDP coordinates. */
export function scalePointerToViewport(
    clientX: number,
    clientY: number,
    rect: { left: number; top: number; width: number; height: number },
): { x: number; y: number } {
    if (rect.width <= 0 || rect.height <= 0) {
        return { x: 0, y: 0 };
    }
    const relX = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
    const relY = Math.max(0, Math.min(1, (clientY - rect.top) / rect.height));
    return {
        x: Math.round(relX * VIEWPORT_WIDTH),
        y: Math.round(relY * VIEWPORT_HEIGHT),
    };
}
