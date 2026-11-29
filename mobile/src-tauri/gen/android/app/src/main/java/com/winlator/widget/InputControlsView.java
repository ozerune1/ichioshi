package com.winlator.widget;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Paint;
import android.graphics.Path;
import android.view.View;

import com.winlator.inputcontrols.Binding;
import com.winlator.inputcontrols.BindingCombo;
import com.winlator.inputcontrols.ControlsProfile;
import com.winlator.xserver.XServer;

/**
 * Ichioshi's stand-in for GameNative's on-screen controls (a visual novel
 * needs none: its game screen moves and clicks the mouse itself). What the
 * runtime's other parts ask of it, answered as "no controls shown".
 */
public class InputControlsView extends View {
    private final Paint paint = new Paint();
    private final Path path = new Path();
    private XServer xServer;

    public InputControlsView(Context context) { super(context); }

    public void setXServer(XServer xServer) { this.xServer = xServer; }
    public boolean isEditMode() { return false; }
    public float getOverlayOpacity() { return 0f; }
    public int getSnappingSize() { return 1; }
    public synchronized ControlsProfile getProfile() { return null; }
    public boolean isShowTouchscreenControls() { return false; }
    public boolean isGyroActive() { return false; }
    public boolean isGyroEnabled() { return false; }
    public int getSecondaryColor() { return 0; }
    public Paint getPaint() { return paint; }
    public Path getPath() { return path; }
    public TouchpadView getTouchpadView() { return null; }
    public XServer getXServer() { return xServer; }
    public int getMaxWidth() { return getWidth(); }
    public int getMaxHeight() { return getHeight(); }
    public void setShooterModeActive(boolean active) {}
    public void handleRadialMenuTouchDown(int pointerId, float x, float y) {}
    public void handleRadialMenuTouchMove(int pointerId, float x, float y) {}
    public void handleRadialMenuTouchUp(int pointerId, boolean commit) {}
    public void handleInputEvent(Binding binding, boolean isActionDown) {}
    public void handleInputEvent(BindingCombo bindingCombo, boolean isActionDown) {}
    public void handleInputEvent(BindingCombo bindingCombo, boolean isActionDown, float offset) {}
    public void handleInputEvent(BindingCombo bindingCombo, boolean isActionDown, float offset, Object source) {}
    public void handleInputEvent(Binding binding, boolean isActionDown, float offset) {}
    public void handleInputEvent(Binding binding, boolean isActionDown, float offset, Object source) {}
    public Bitmap getIcon(byte id) { return null; }
}
