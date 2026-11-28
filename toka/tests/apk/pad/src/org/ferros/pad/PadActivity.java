package org.ferros.pad;

import android.app.Activity;
import android.os.Bundle;

// The pad's one activity: its whole window is a PadView.
public class PadActivity extends Activity {
    // Puts a fresh PadView in the window when the activity is created.
    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        setContentView(new PadView(this));
    }
}
