# The JNI entry points are found by name from native code, so nothing about `Native` may
# be renamed or removed. R8 cannot see the reference: it is a string inside a `.so`.
-keep class org.retrostack.trs80.Native { *; }

# Kotlin's metadata is what makes a stack trace in a crash report readable. Keeping it
# costs a few kilobytes and is the difference between a line number and an address.
-keepattributes SourceFile,LineNumberTable,*Annotation*
-renamesourcefileattribute SourceFile
