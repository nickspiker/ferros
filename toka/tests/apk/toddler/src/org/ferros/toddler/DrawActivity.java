package org.ferros.toddler;

import android.app.Activity;
import android.os.Bundle;

// The one activity: its whole window is a DrawView.
public class DrawActivity extends Activity {
    // Puts a fresh DrawView in the window when the activity is created.
    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        setContentView(new DrawView(this));
    }
}
