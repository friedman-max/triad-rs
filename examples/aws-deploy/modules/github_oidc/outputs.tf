output "plan_role_arn" {
  description = "Role ARN for the plan workflow. Set it as the GitHub variable AWS_PLAN_ROLE_ARN. It is not a secret."
  value       = aws_iam_role.plan.arn
}

output "oidc_provider_arn" {
  description = "GitHub OIDC provider ARN."
  value       = local.oidc_provider_arn
}
