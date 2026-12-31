# Sourced only by the disposable AVD fixture after its identity check.
sdk="$ANDROID_HOME/platforms/android-36/android.jar"
tools="$ANDROID_HOME/build-tools/36.0.0"
javac --release 17 -classpath "$sdk" -d "$work" android/Probe.java
"$tools/d8" --lib "$sdk" --min-api 31 --output "$work" "$work/lab/ruix/counter/Probe.class"
"$tools/aapt2" link -I "$sdk" --manifest android/AndroidManifest.xml -o "$work/probe.apk"
(cd "$work" && jar uf probe.apk classes.dex)
keytool -genkeypair -alias lab -keystore "$work/temp.p12" -storepass disposable \
    -keyalg EC -dname CN=Disposable -validity 1
"$tools/apksigner" sign --ks "$work/temp.p12" --ks-pass pass:disposable "$work/probe.apk"
for _ in {1..90}; do
    [[ $("${device[@]}" shell getprop sys.boot_completed | tr -d '\r') == 1 ]] && break
    sleep 1
done
"${device[@]}" install "$work/probe.apk"
out=$("${device[@]}" shell am instrument -w lab.ruix.counter/.Probe)
echo "$out"
[[ $out == *"old_tag_valid replacement_rejects"* && $out == *"INSTRUMENTATION_CODE: -1"* ]]
