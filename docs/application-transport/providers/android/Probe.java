// Disposable Android framework test. No permissions, network or real keys.
package lab.ruix.counter;

import android.app.Instrumentation;
import android.os.Bundle;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyInfo;
import android.security.keystore.KeyProperties;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.KeyStore;
import java.security.MessageDigest;
import javax.crypto.KeyGenerator;
import javax.crypto.Mac;
import javax.crypto.SecretKey;
import javax.crypto.SecretKeyFactory;

public final class Probe extends Instrumentation {
    private static final String STORE = "AndroidKeyStore";
    private static final String ALIAS = "synthetic-floor";

    private static byte[] tag(SecretKey key, int floor) throws Exception {
        Mac mac = Mac.getInstance("HmacSHA256");
        mac.init(key);
        mac.update((byte)floor);
        return mac.doFinal();
    }

    @Override public void onCreate(Bundle args) {
        Bundle result = new Bundle();
        try {
            Path path = getTargetContext().getNoBackupFilesDir().toPath().resolve("tag");
            KeyStore ks = KeyStore.getInstance(STORE);
            ks.load(null);
            if (ks.containsAlias(ALIAS)) throw new IllegalStateException();
            KeyGenerator g = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_HMAC_SHA256, STORE);
            g.init(new KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_SIGN)
                    .setKeySize(256).build());
            SecretKey key = g.generateKey();
            if (key.getEncoded() != null) throw new IllegalStateException();
            KeyInfo info = (KeyInfo) SecretKeyFactory.getInstance(key.getAlgorithm(), STORE)
                    .getKeySpec(key, KeyInfo.class);
            byte[] old = tag(key, 1);
            Files.write(path, old);
            Files.write(path, tag(key, 2));
            Files.write(path, old);
            ks.load(null);
            key = (SecretKey)ks.getKey(ALIAS, null);
            if (!MessageDigest.isEqual(Files.readAllBytes(path), tag(key, 1)))
                throw new IllegalStateException();
            ks.deleteEntry(ALIAS);
            if (ks.containsAlias(ALIAS)) throw new IllegalStateException();
            if (MessageDigest.isEqual(old, tag(g.generateKey(), 1)))
                throw new IllegalStateException();
            ks.deleteEntry(ALIAS);
            Files.delete(path);
            result.putString("probe", "old_tag_valid replacement_rejects level=" + info.getSecurityLevel()
                    + " strongbox=" + getTargetContext().getPackageManager()
                    .hasSystemFeature("android.hardware.strongbox_keystore"));
            finish(-1, result);
        } catch (Exception e) {
            result.putString("error", e.toString());
            finish(0, result);
        }
    }
}
