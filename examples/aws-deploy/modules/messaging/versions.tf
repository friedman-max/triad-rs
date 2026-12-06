terraform {
  required_version = ">= 1.6" # also works with OpenTofu >= 1.6

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 6.0"
    }
  }
}
