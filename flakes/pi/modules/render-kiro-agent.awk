NR == 1 {
  print
  print "name: kiro-spec-orchestrator"
  print "model: inherit"
  print "systemPromptMode: replace"
  print "inheritProjectContext: true"
  print "inheritSkills: true"
  next
}
/^mode:|^model:|^variant:|^temperature:/ { next }
/^permission:/ { skip = 1; next }
skip && /^---$/ { skip = 0; print; next }
skip { next }
{ print }
