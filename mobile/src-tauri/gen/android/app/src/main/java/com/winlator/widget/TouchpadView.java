package com.winlator.widget;

/**
 * Ichioshi's stand-in for GameNative's touchpad (its game screen has its
 * own touch handling): the numbers the runtime's other parts use.
 */
public final class TouchpadView {
    public static final byte MAX_TAP_TRAVEL_DISTANCE = 10;
    public static final short MAX_TAP_MILLISECONDS = 200;
    public static final float CURSOR_ACCELERATION = 1.5f;
    public static final byte CURSOR_ACCELERATION_THRESHOLD = 6;

    public float[] computeDeltaPoint(float lastX, float lastY, float x, float y) {
        return new float[] {x - lastX, y - lastY};
    }
    private TouchpadView() {}
}
