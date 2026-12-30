# A model for tests

`two-stem.onnx` and its `manifest.json` are an ONNX graph written by hand for tests that need a
model from disk, such as the attached agent's split in `crates/automation`. It is no trained model
and separates nothing: one convolution, one frame wide, over stereo windows of 4096 frames at
8 kHz. Stem *Quarter* is the input times 0.25. Stem *Swapped* is the input times 0.75 with its two
sides exchanged.

Both files are Suhina's own, CC0-1.0. `src/model_tests.rs` (`the_fixture_is_the_graph_written_here`)
writes the graph and compares it with the files. To write them again after an intended change:

```sh
SUHINA_BLESS=1 cargo test -p suhina-separation the_fixture_is_the_graph_written_here
```
